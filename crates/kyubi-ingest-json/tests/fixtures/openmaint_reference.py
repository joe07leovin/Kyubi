"""Compatibility oracle using the retained legacy vendor entry, without HTTP."""
import json
import sys
from kyubi_openmaint.plugin import ADAPTERS, Profile

request = json.load(sys.stdin)
profile = Profile.load(bytes.fromhex(request["profile_hex"]))
plugin = ADAPTERS[profile.connection.plugin](profile)
body = json.loads(bytes.fromhex(request["response_hex"]))


class Reader:
    def get_json(self, path):
        self.path = path
        return body


reader = Reader()
page = plugin.read_page(reader, None)
print(json.dumps({"profile_digest": profile.digest, "legacy_path": reader.path,
                  "submissions": [plugin.encode(value) for value in page.entities],
                  "next_token": page.next_token}))
