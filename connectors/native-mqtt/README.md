# Installed Kokonoe publishers

One executable provides two independently installed destination packages: MQTT JSON and Sparkplug B.
Build `kyubi-mqtt-adapter`, then package each desired format into a new directory:

```powershell
.\connectors\native-mqtt\package.ps1 -Executable .\target\debug\kyubi-mqtt-adapter.exe -Format json -Output <new-json-package-directory>
.\connectors\native-mqtt\package.ps1 -Executable .\target\debug\kyubi-mqtt-adapter.exe -Format sparkplug -Output <new-sparkplug-package-directory>
```

Review/install the exact packages, create an installed connection candidate with resource `sink`,
and complete its declared broker/security settings. Review, test and explicitly apply through the
same connections commands as other installed packages. Credentials are provider references.

Each destination owns its compacted sealed evidence, confirmed broker position, topic ownership,
will and (for Sparkplug) birth/death sequence under its private package data directory.
The collector retains a separate authoritative destination progress file. No progress advances
before broker confirmation. A crash can replay data; it cannot skip an unconfirmed sequence.
Compacted evidence preserves forward-time latest values and unresolved gap references. At its
configured record/byte budget delivery stops rather than discarding evidence.

MQTT JSON writes every message through Kyubi's one output encoding layer, in the format its
connection names (`format`, the readable JSON every message output sends): a reading and a gap go
to their point's retained state topic, exactly the topic they always went to; a context set goes
out as one retained message per asset the output's selection admits, on the topic it always had
(`kyubi/context/<log>/<asset id>`), and one no longer owned is cleared; every other record kind
is declared not sent, with why, on "Will send" (a history recovery's readings go out as
readings). A connection saved with the old payload shape carries onto the format once, as a
recorded revision; its map is signed again (the edge schema's version 2).

Changes to approved context clear vacated retained topics before publishing the new birth.
Replica publishing has an independent data directory, positions and client identity suffix.
The local WAL and verified imported replica both use `sink-v1`; neither publisher writes to a PLC.
Old built-in face configuration is intentionally unsupported during development.
