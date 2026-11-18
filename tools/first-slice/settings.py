"""What the first-slice folder holds: data, read by prepare.py."""
SETTINGS = {
    "edge": "first-slice",
    "site": {"id": "demo-site", "label": "Demo site", "purpose": "Press hall"},
    "by": "owner",
    "schema": ["isa95"],
    "naming": ["industrial"],
    "dictionary": ["ONT-001"],
    "defaults": {"enterprise": "demo-company", "site": "demo-site", "area": "press-hall", "unit": "line-1", "equipment": "press-1"},
    "case": {
        "id": "press-line",
        "policy": {"interval_ms": 100},
        "manifest_command": ["{root}/target/debug/native-melsec-mc{suffix}", "--package-manifest", "{artifact_name}", "{artifact_hash}", "{artifact_bytes}"],
        "settings": {"endpoint": "{endpoint}", "points": '["D:100", "D:101", "D:102", "M:7"]'},
        "channels": [
            {"protocol": {"namespace": "melsec-mc"}, "address": "D:100", "encoding": "u16be"},
            {"protocol": {"namespace": "melsec-mc"}, "address": "D:101", "encoding": "u16be"},
            {"protocol": {"namespace": "melsec-mc"}, "address": "D:102", "encoding": "u16be"},
            {"protocol": {"namespace": "melsec-mc"}, "address": "M:7", "encoding": "bool"},
        ],
    },
}
