"""Restart and ownership tests without a service, Docker or external dependencies."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from selvedge_connector.contract import submission, identity_digest
from selvedge_connector.outbox import Outbox, OutboxError


def item(revision="1", payload=b"{}"):
    return submission(scope="a", instance="cmms", entity_kind="work_order", external_id="42",
                      revision=revision, config_digest="00" * 32, payload=payload)


def receipt(value, seq=1):
    return dict(version=1, durable=True, identity_digest=identity_digest(value), content_digest=value["content_digest"],
                record_ref={"log": "test-edge/raw", "seq": seq}, record_hash="11" * 32)


class OutboxTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.path = Path(self.directory.name) / "outbox.db"

    def open(self, **kwargs):
        return Outbox(self.path, scope="a", instance="cmms", **kwargs)

    def test_partial_receipts_restart_and_atomic_checkpoint(self):
        a, b = item(), item("2")
        with self.open() as box:
            box.stage([a, b], expected_checkpoint=None, next_token="page-two")
            box.acknowledge(receipt(a))
            self.assertIsNone(box.checkpoint)
            with self.assertRaises(OutboxError):
                box.finish()
        with self.open() as box:
            self.assertEqual(box.next_pending()[0], identity_digest(b))
            with self.assertRaises(OutboxError):
                box.acknowledge(receipt(item("unrelated")))
            box.acknowledge(receipt(b, 2))
            # Simulate a crash after ACK persistence but before checkpoint commit.
        with self.open() as box:
            self.assertIsNone(box.next_pending())
            box.finish()
            self.assertEqual(box.checkpoint, "page-two")
            self.assertFalse(box.has_page)
            box.stage([], expected_checkpoint="page-two", next_token=None)
            box.finish()
            self.assertIsNone(box.checkpoint)

    def test_lost_reply_retries_identical_bytes(self):
        retained = []
        class LostReply:
            def send(self, body):
                retained.append(body)
                raise OutboxError("lost ACK after durable accept")
        with self.open() as box:
            box.stage([item()], expected_checkpoint=None, next_token="next")
            with self.assertRaises(OutboxError):
                box.deliver(LostReply())
        class Retry:
            def send(self, body):
                self_outer.assertEqual(body, retained[0])
                return receipt(json.loads(body))
        self_outer = self
        with self.open() as box:
            box.deliver(Retry())
            self.assertEqual(box.checkpoint, "next")

    def test_owner_binding_and_capacity(self):
        with self.open(max_items=1) as box:
            with self.assertRaises(OutboxError):
                box.stage([item(), item("2")], expected_checkpoint=None, next_token="next")
            self.assertFalse(box.has_page)
            with self.assertRaises(OutboxError):
                self.open()
            code = "from selvedge_connector.outbox import Outbox; Outbox(%r,scope='a',instance='cmms')" % str(self.path)
            child = subprocess.run([sys.executable, "-c", code], capture_output=True, timeout=5)
            self.assertNotEqual(child.returncode, 0)
            self.assertIn(b"already owned", child.stderr)
        with self.assertRaises(OutboxError):
            Outbox(self.path, scope="other", instance="cmms")
        with self.open(max_bytes=1024) as box:
            with self.assertRaises(OutboxError):
                box.stage([item(payload=json.dumps({"x": "a" * 1000}).encode())], expected_checkpoint=None, next_token=None)
            self.assertFalse(box.has_page)

    def test_stale_checkpoint_wrong_receipt_and_conflict(self):
        with self.open() as box:
            with self.assertRaises(OutboxError):
                box.stage([item()], expected_checkpoint="wrong", next_token=None)
            with self.assertRaises(OutboxError):
                box.stage([item(), item(payload=b'{"changed":true}')], expected_checkpoint=None, next_token=None)
            self.assertFalse(box.has_page)
            box.stage([item()], expected_checkpoint=None, next_token="next")
            for bad in (dict(receipt(item()), durable=False), dict(receipt(item()), content_digest="22"*32),
                        dict(receipt(item()), record_ref={"log":"test-edge/raw", "seq":True})):
                with self.assertRaises(OutboxError):
                    box.acknowledge(bad)
            self.assertIsNone(box.checkpoint)
            box.acknowledge(receipt(item()))
            with self.assertRaises(OutboxError):
                box.acknowledge(receipt(item(), 99))

    def test_runtime_recovers_before_polling_and_resumes_cursor(self):
        from selvedge_connector.runtime import poll_to_outbox, Page
        events = []
        class Reader:
            def check_cancelled(self):
                pass
            def close(self):
                pass
        class Sender:
            def send(self, body):
                value = json.loads(body)
                events.append("delivered:" + value["revision"]["value"])
                return receipt(value)
        class Plugin:
            def read_page(self, reader, token):
                events.append("polled:" + str(token))
                return Page(("2",), None)
        with self.open() as box:
            box.stage([item()], expected_checkpoint=None, next_token="resume-here")
        with self.open() as box:
            poll_to_outbox(Plugin(), Reader(), box, Sender(), lambda revision: item(revision))
            self.assertEqual(events, ["delivered:1", "polled:resume-here", "delivered:2"])
            self.assertFalse(box.has_page)
