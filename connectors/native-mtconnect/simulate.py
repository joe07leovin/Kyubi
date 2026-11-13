"""Small MTConnect 2.2 probe/current/sample agent with controlled sequence loss."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import runpy
import sys
from urllib.parse import urlsplit, parse_qs
ROOT = Path(__file__).resolve().parents[2]
COMMON = runpy.run_path(str(ROOT/'crates/kyubi-plant-source/tests/fixture.py'))
CONTROL = Path(sys.argv[2]) if len(sys.argv) > 2 else None


class Agent(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass
    def do_GET(self):
        url = urlsplit(self.path)
        mode = COMMON['mode'](CONTROL)
        if mode == 'bad':
            self.send_response(503); self.end_headers(); return
        if url.path == '/probe':
            body = '<MTConnectDevices xmlns="urn:mtconnect.org:MTConnectDevices:2.2"><Header instanceId="7"/><Devices><Device id="dev"><DataItems><DataItem id="temp" type="TEMPERATURE" category="SAMPLE"/></DataItems></Device></Devices></MTConnectDevices>'
        elif url.path in ('/current', '/sample'):
            sequence = int(parse_qs(url.query).get('from', ['1'])[0])
            first = sequence+2 if mode == 'gap' and url.path == '/sample' else 1
            sequence = max(sequence, first)
            body = f'<MTConnectStreams xmlns="urn:mtconnect.org:MTConnectStreams:2.2"><Header instanceId="7" firstSequence="{first}" lastSequence="{sequence}" nextSequence="{sequence+1}"/><Streams><DeviceStream><ComponentStream><Samples><Temperature dataItemId="temp" sequence="{sequence}" timestamp="2026-01-01T00:00:00.123Z">{sequence}.250</Temperature></Samples></ComponentStream></DeviceStream></Streams></MTConnectStreams>'
        else:
            self.send_response(404); self.end_headers(); return
        body = body.encode()
        self.send_response(200); self.send_header('Content-Type', 'application/xml'); self.send_header('Content-Length', str(len(body))); self.end_headers(); self.wfile.write(body)


if __name__ == '__main__':
    server = ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1])), Agent)
    print(f'READY http://127.0.0.1:{server.server_port}/', flush=True)
    server.serve_forever()
