"""The passive witness counts outgoing notifications, never value writes."""
import json
from pathlib import Path
import runpy
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import Mock, patch
from asyncua import ua
from asyncua.server.uaprocessor import UaProcessor

Hook = runpy.run_path(str(Path(__file__).with_name("sent_witness.py")))["SentWitness"]


class SentBoundary(unittest.TestCase):
    def test_only_actual_send_is_counted_and_retry_is_the_same_event(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(UaProcessor, "send_response", new=Mock()) as send:
            root = Path(directory)
            node = SimpleNamespace(nodeid=ua.NodeId("Counter", 2))
            server = SimpleNamespace(iserver=object(), subscribe_server_callback=Mock())
            profile = dict(source="source", ledger=str(root/"sent"), ledger_bytes=4096,
                           claims=str(root/"claims"), start=str(root/"start"), maximum_monitored_items=1,
                           readiness_marker=str(root/"monitored"))
            hook = Hook(server, profile, [(node, "counter")])
            try:
                request = ua.MonitoredItemCreateRequest()
                request.ItemToMonitor.NodeId = node.nodeid
                request.RequestedParameters.ClientHandle = 7
                params = ua.CreateMonitoredItemsParameters(SubscriptionId=1, ItemsToCreate=[request])
                hook.monitored(SimpleNamespace(is_external=True, request_params=params,
                                               response_params=[ua.MonitoredItemCreateResult()]), None)
                self.assertTrue((root/"monitored").exists())
                processor = SimpleNamespace(iserver=server.iserver, _transport=SimpleNamespace(is_closing=lambda: False))
                self.assertEqual((root/"sent").read_bytes(), b"")
                UaProcessor.send_response(processor, 0, None, ua.ReadResponse())
                self.assertEqual((root/"sent").read_bytes(), b"")
                response = ua.PublishResponse()
                response.Parameters.SubscriptionId = 1
                response.Parameters.NotificationMessage.NotificationData = [ua.DataChangeNotification(
                    MonitoredItems=[ua.MonitoredItemNotification(ClientHandle=7,
                         Value=ua.DataValue(ua.Variant(1, ua.VariantType.UInt64)))])]
                UaProcessor.send_response(processor, 0, None, response)
                self.assertEqual((root/"sent").read_bytes(), b"", "Setup traffic is outside the measurement window")
                (root/"start").touch()
                UaProcessor.send_response(processor, 0, None, response)
                UaProcessor.send_response(processor, 0, None, response)
                rows = [json.loads(line) for line in (root/"sent").read_text().splitlines()]
                times = [row.pop("time_ms") for row in rows]
                self.assertTrue(all(type(value) is int and value > 0 for value in times))
                self.assertEqual(rows, [dict(channel="source/counter", value=1, replayed=False),
                                        dict(channel="source/counter", value=1, replayed=True)])
                hook.checkpoint()  # The generator finished; transport stays alive.
                response.Parameters.NotificationMessage.NotificationData[0].MonitoredItems[0].Value = ua.DataValue(ua.Variant(2, ua.VariantType.UInt64))
                UaProcessor.send_response(processor, 0, None, response)
                self.assertEqual(json.loads((root/"claims").read_text()), dict(sent=3))
                self.assertEqual(len((root/"sent").read_text().splitlines()), 3)
                processor._transport.is_closing = lambda: True
                UaProcessor.send_response(processor, 0, None, response)
                self.assertEqual(hook.attempts, 3, "Writing to a closed transport is not a sent notification")
                self.assertEqual(send.call_count, 6)
            finally:
                hook.close()
            self.assertEqual(json.loads((root/"claims").read_text()), dict(sent=3))

    def test_unmapped_sent_item_stops_the_fixture_instead_of_hiding_a_send(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(UaProcessor, "send_response", new=Mock()):
            root = Path(directory)
            server = SimpleNamespace(iserver=object(), subscribe_server_callback=Mock())
            profile = dict(source="source", ledger=str(root/"sent"), ledger_bytes=4096,
                           claims=str(root/"claims"), maximum_monitored_items=1)
            hook = Hook(server, profile, [])
            response = ua.PublishResponse()
            response.Parameters.NotificationMessage.NotificationData = [ua.DataChangeNotification(
                MonitoredItems=[ua.MonitoredItemNotification(ClientHandle=7)])]
            try:
                with self.assertRaisesRegex(SystemExit, "sent witness failed"):
                    UaProcessor.send_response(SimpleNamespace(iserver=server.iserver, _transport=SimpleNamespace(is_closing=lambda: False)), 0, None, response)
            finally:
                hook.close()


if __name__ == "__main__":
    unittest.main()
