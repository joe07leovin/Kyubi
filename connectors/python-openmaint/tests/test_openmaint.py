"""Synthetic CMDBuild-v3-shaped API; not an actual openMAINT installation."""
from contextlib import redirect_stderr, redirect_stdout
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from io import StringIO
import json
import os
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch
from urllib.parse import parse_qs, urlsplit

from kyubi_openmaint import Profile, Cards
from kyubi_openmaint.__main__ import main
from kyubi_connector.contract import identity_digest
from kyubi_connector.http import ConnectorError
from kyubi_connector.outbox import Outbox
from kyubi_connector.runtime import poll_pages, poll_to_outbox


def profile(base="https://example.invalid/openmaint/services/rest/v3/"):
    return dict(version=1, api_contract="cmdbuild-4.0-rest-v3", class_name="DemoAsset", session_env="OPENMAINT_SESSION",
                page_size=2, connection=dict(version=1, scope="demo-plant", instance="maint-assets", plugin="openmaint_v3_cards",
                base_url=base, resources=["DemoAsset"], poll_seconds=30, bearer_env=None, limits={"attempts":2}))


def card(n):
    return {"_id": n, "_type": "DemoAsset", "Code": "P-%03d" % n, "VendorStatus": "InService"}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass
    def do_GET(self):
        self.server.requests.append((self.path, self.headers.get("CMDBuild-Authorization")))
        status = 200
        if self.headers.get("CMDBuild-Authorization") != "fixture-session":
            status, body = 401, {"error":"must never be logged"}
        elif urlsplit(self.path).path != "/openmaint/services/rest/v3/classes/DemoAsset/cards":
            status, body = 404, {}
        else:
            query = parse_qs(urlsplit(self.path).query)
            start, limit = int(query["start"][0]), int(query["limit"][0])
            body = {"success":True, "data":[card(n) for n in range(start+1,min(start+limit+1,4))], "meta":{"total":3}}
        data=json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type","application/json")
        self.send_header("Content-Length",str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class OpenMaintTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server=ThreadingHTTPServer(("127.0.0.1",0),Handler)
        cls.server.daemon_threads=True
        cls.server.requests=[]
        cls.thread=threading.Thread(target=cls.server.serve_forever,daemon=True)
        cls.thread.start()
        cls.base="http://127.0.0.1:%d/openmaint/services/rest/v3/" % cls.server.server_port
    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown();cls.server.server_close();cls.thread.join(2)
    def prepared(self):
        p=Profile.load(json.dumps(profile(self.base)).encode())
        reader=p.reader(environment={"OPENMAINT_SESSION":"fixture-session"},allow_loopback_http=True)
        self.addCleanup(reader.close)
        return Cards(p),reader

    def test_pages_session_header_and_unchanged_vendor_fields(self):
        plugin,reader=self.prepared()
        values=[entity for page in poll_pages(plugin,reader) for entity in page.entities]
        self.assertEqual([value["_id"] for value in values],[1,2,3])
        encoded=plugin.encode(values[0])
        self.assertEqual(json.loads(bytes.fromhex(encoded["payload_hex"])),card(1))
        self.assertEqual(encoded["entity_kind"],"cmdbuild.card.DemoAsset")
        self.assertEqual(encoded["revision"]["strategy"],"content_sha256")
        self.assertEqual(plugin.capabilities["stable_order"],False)
        self.assertFalse(plugin.capabilities["explicit_deletions"])

    def test_cli_preview_reads_one_page_without_delivery_or_sensitive_output(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "profile.json"
            path.write_text(json.dumps(profile(self.base)), encoding="utf-8")
            stdout = StringIO()
            before = len(self.server.requests)
            with patch.dict(os.environ, {"OPENMAINT_SESSION": "fixture-session"}), redirect_stdout(stdout):
                main(["--profile", str(path), "--preview", "--allow-loopback-http"])
            self.assertEqual(len(self.server.requests) - before, 1)
            self.assertEqual(set(Path(directory).iterdir()), {path})
            self.assertEqual(json.loads(stdout.getvalue()), {
                "scope": "demo-plant", "instance": "maint-assets", "resource": "DemoAsset",
                "profile_digest": Profile.load(path.read_bytes()).digest,
                "page_records": profile()["page_size"], "has_more": True,
            })

    def test_stale_review_refuses_delivery_before_network_or_outbox(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "profile.json"
            data = profile(self.base)
            reviewed = Profile.load(json.dumps(data).encode()).digest
            data["page_size"] += 1
            path.write_text(json.dumps(data), encoding="utf-8")
            outbox = Path(directory) / "outbox.db"
            before = len(self.server.requests)
            stderr = StringIO()
            with redirect_stderr(stderr), self.assertRaises(SystemExit):
                main(["--profile", str(path), "--expect-profile-digest", reviewed,
                      "--outbox", str(outbox), "--ingress", self.base])
            self.assertIn("profile changed after review", stderr.getvalue())
            self.assertEqual(len(self.server.requests), before)
            self.assertFalse(outbox.exists())

    def test_snapshot_hash_changes_only_with_submitted_entity(self):
        plugin,_=self.prepared()
        a=plugin.encode(card(1));b=plugin.encode(dict(reversed(list(card(1).items()))))
        self.assertEqual(identity_digest(a),identity_digest(b))
        changed=card(1);changed["VendorStatus"]="OutOfService"
        self.assertNotEqual(identity_digest(a),identity_digest(plugin.encode(changed)))
        other=profile(self.base);other["page_size"]=3
        second=Cards(Profile.load(json.dumps(other).encode())).encode(card(1))
        self.assertNotEqual(a["config_digest"],second["config_digest"])
        self.assertEqual(identity_digest(a),identity_digest(second))

    def test_wrong_schema_id_scope_and_cursor_are_refused(self):
        plugin,reader=self.prepared()
        class Reply:
            def __init__(self,body):self.body=body
            def get_json(self,_):return self.body
        for body in ({"success":False,"data":[]}, {"success":True,"data":{}},
                     {"success":True,"data":[dict(card(1),_id=True)]},
                     {"success":True,"data":[dict(card(1),_type="Other")]},
                     {"success":True,"data":[card(1),card(1)]},
                     {"success":True,"data":[card(1),card(2),card(3)]}):
            with self.subTest(body=body),self.assertRaises(ConnectorError):
                plugin.read_page(Reply(body),None)
        for cursor in ("wrong",json.dumps({"class":"Other","limit":2,"offset":2}),
                       json.dumps({"class":"DemoAsset","limit":2,"offset":True})):
            with self.assertRaises(ConnectorError):plugin.read_page(reader,cursor)
        self.assertEqual(plugin.read_page(Reply({"success":True,"data":[]}),None).entities,())

    def test_expired_session_is_not_retried_and_secrets_are_redacted(self):
        p=Profile.load(json.dumps(profile(self.base)).encode())
        reader=p.reader(environment={"OPENMAINT_SESSION":"expired-fixture-secret"},allow_loopback_http=True)
        self.addCleanup(reader.close)
        before=len(self.server.requests)
        with self.assertRaises(ConnectorError) as caught:
            Cards(p).read_page(reader,None)
        self.assertEqual(len(self.server.requests),before+1)
        self.assertNotIn("expired-fixture-secret",str(caught.exception))
        self.assertNotIn("must never be logged",str(caught.exception))
        with self.assertRaises(ValueError):p.reader(environment={})
        self.assertNotIn("fixture-session",repr(p))

    def test_restart_finishes_pending_page_before_resuming_vendor_offset(self):
        plugin,reader=self.prepared()
        first=plugin.read_page(reader,None)
        sent=[]
        class ReceiptFixture:
            def send(self,body):
                value=json.loads(body);sent.append(value["external_id"])
                return dict(version=1,durable=True,identity_digest=identity_digest(value),content_digest=value["content_digest"],
                            record_ref={"log":"fixture/raw","seq":int(value["external_id"])},record_hash="11"*32)
        sender=ReceiptFixture()
        with tempfile.TemporaryDirectory() as temporary:
            path=Path(temporary)/"outbox.db"
            with Outbox(path,scope="demo-plant",instance="maint-assets") as box:
                box.stage((plugin.encode(v) for v in first.entities),expected_checkpoint=None,next_token=first.next_token)
                box.acknowledge(sender.send(box.next_pending()[2]))
            before=len(self.server.requests)
            with Outbox(path,scope="demo-plant",instance="maint-assets") as box:
                poll_to_outbox(plugin,reader,box,sender,plugin.encode)
                self.assertFalse(box.has_page)
            self.assertEqual(sent,["1","2","3"])
            self.assertEqual(parse_qs(urlsplit(self.server.requests[before][0]).query)["start"],["2"])

    def test_unpinned_api_paths_and_wrong_auth_profiles_refused(self):
        for change in ({"api_contract":"v4"},{"class_name":"../sessions"},{"page_size":True}):
            raw=profile();raw.update(change)
            with self.assertRaises(ValueError):Profile.load(json.dumps(raw).encode())
        for url in ("https://example.invalid/services/rest/v4/","https://example.invalid/services/rest/v3/../v3/"):
            raw=profile(url)
            with self.assertRaises(ValueError):Profile.load(json.dumps(raw).encode())
        raw=profile();raw["connection"]["bearer_env"]="TOKEN"
        with self.assertRaises(ValueError):Profile.load(json.dumps(raw).encode())

    def test_short_pages_require_count_or_actual_empty_page(self):
        plugin,_=self.prepared()
        class Reply:
            def __init__(self,body):self.body=body
            def get_json(self,_):return self.body
        capped=plugin.read_page(Reply({"success":True,"data":[card(1)],"meta":{"total":3}}),None)
        self.assertIsNotNone(capped.next_token)
        no_count=plugin.read_page(Reply({"success":True,"data":[card(1)]}),None)
        self.assertIsNotNone(no_count.next_token)
        end=plugin.read_page(Reply({"success":True,"data":[]}),no_count.next_token)
        self.assertIsNone(end.next_token)
        for metadata in ({"total":True},{"total":-1},{"total":2}):
            with self.assertRaises(ConnectorError):
                plugin.read_page(Reply({"success":True,"data":[],"meta":metadata}),None)

    def test_workflow_route_orders_by_id_and_has_its_own_identity(self):
        from kyubi_openmaint.plugin import ProcessInstances
        config = profile(self.base)
        config["class_name"] = "CorrectiveMaint"
        config["connection"].update(plugin="openmaint_v3_process_instances", resources=["CorrectiveMaint"])
        plugin = ProcessInstances(Profile.load(json.dumps(config).encode()))
        row = {"_id": 422907, "_type": "CorrectiveMaint", "_ProcessStatus_description": "Execution"}

        class Reader:
            def get_json(self, path):
                parsed = urlsplit(path)
                self_test.assertEqual(parsed.path, "processes/CorrectiveMaint/instances")
                sort = json.loads(parse_qs(parsed.query)["sort"][0])
                self_test.assertEqual(sort, [{"property": "_id", "direction": "ASC"}])
                return {"success": True, "data": [row], "meta": {"total": 2}}

        self_test = self
        page = plugin.read_page(Reader(), None)
        self.assertEqual(json.loads(page.next_token)["process"], "CorrectiveMaint")
        encoded = plugin.encode(page.entities[0])
        self.assertEqual(encoded["entity_kind"], "cmdbuild.process.CorrectiveMaint")
        self.assertEqual(json.loads(bytes.fromhex(encoded["payload_hex"])), row)
