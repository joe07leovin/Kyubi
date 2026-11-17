"""Passive observer at asyncua's outgoing PublishResponse boundary, fixture only.

Uses asyncua's decoded types and existing send method; no generator, socket proxy
or protocol codec. Server-side value changes alone are not evidence of a send.
"""
import json
from pathlib import Path
import runpy


class SentWitness:
    def __init__(self, server, profile, nodes):
        from asyncua import ua
        from asyncua.common.callback import CallbackType
        from asyncua.server.uaprocessor import UaProcessor
        self.server, self.profile = server, profile
        self.addresses = {node.nodeid: address for node, address in nodes}
        self.handles, self.highest = {}, {}
        self.attempts = 0
        self.measuring = not profile.get("start")
        writer = runpy.run_path(str(Path(__file__).resolve().parents[3] / "tools/stress/witness.py"))["Witness"]
        self.ledger = writer(Path(profile["ledger"]), profile["ledger_bytes"])
        original = UaProcessor.send_response
        self.original, self.processor_class = original, UaProcessor
        def send(processor, requesthandle, seqhdr, response, *args, **kwargs):
            result = original(processor, requesthandle, seqhdr, response, *args, **kwargs)
            if processor.iserver is server.iserver and isinstance(response, ua.PublishResponse) and not processor._transport.is_closing():
                self.measuring = self.measuring or Path(profile["start"]).exists()
                if not self.measuring:
                    return result
                try:
                    self.published(response.Parameters)
                except Exception as error:
                    # An incomplete witness must stop the fixture and fail the run.
                    raise SystemExit(f"Simulator sent witness failed: {error}") from error
            return result
        self.wrapper = send
        UaProcessor.send_response = send
        server.subscribe_server_callback(CallbackType.ItemSubscriptionCreated, self.monitored)

    def monitored(self, event, service):
        if not event.is_external:
            return
        if self.profile.get("readiness_marker"):
            Path(self.profile["readiness_marker"]).touch()
        # Keep bounded retired handles too: an already queued final response may
        # arrive after subscription deletion. Never silently discard that send.
        for item, result in zip(event.request_params.ItemsToCreate, event.response_params):
            if result.StatusCode.is_good():
                key = (event.request_params.SubscriptionId, item.RequestedParameters.ClientHandle)
                self.handles[key] = self.addresses.get(item.ItemToMonitor.NodeId)
                if len(self.handles) > self.profile["maximum_monitored_items"]:
                    raise SystemExit("Simulator witness monitored-item budget exhausted")

    def published(self, result):
        from asyncua import ua
        for body in result.NotificationMessage.NotificationData:
            if not isinstance(body, ua.DataChangeNotification):
                continue
            for item in body.MonitoredItems:
                address = self.handles[(result.SubscriptionId, item.ClientHandle)]
                if address is None:
                    continue  # Explicitly created auxiliary/status item, not a selected fixture point.
                value = item.Value.Value.Value
                replayed = address in self.highest and value <= self.highest[address]
                self.attempts += 1
                self.ledger.sent(self.profile["source"] + "/" + address, value, replayed)
                self.highest[address] = max(value, self.highest.get(address, value))
        self.checkpoint()

    def checkpoint(self):
        """Keep final queued sends observable after the generator has stopped."""
        self.ledger.flush()
        claims = Path(self.profile["claims"])
        pending = claims.with_name(claims.name + ".pending")
        pending.write_text(json.dumps({"sent": self.attempts}), encoding="utf-8")
        pending.replace(claims)

    def close(self):
        self.checkpoint()
        if self.processor_class.send_response is self.wrapper:
            self.processor_class.send_response = self.original
        self.ledger.close()
