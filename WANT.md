# KYUBI — what I want

## The product
Kyubi reads data from PLCs and business systems (CMMS/ERP), seals every
reading into a local tamper-evident log, and publishes it over MQTT/Sparkplug.
On top of that it adds context (assets, meaning, documents, tickets) and lets
people send approved writes back to devices/business systems, confirmed by
reading the value back.

## Working now
- Sealed local log (WAL), verify/read/export
- OPC UA reading, MQTT JSON + Sparkplug publishing
- Installed adapter packages (PLC4X/Modbus proven) collecting into the log
- Separate write gateway (simulator only)

## Next, in order
1. Adapters: OPC UA, PLC4X and our own adapters all go through ONE adapter path
2. Credentials for adapters (env-var references, never stored in plain text)
3. Business systems read natively (retire the Python runner)
4. Approved business actions with readback

UI: I will provide the design. Do not build UI until I do.

## Never break
- Log integrity: nothing acknowledged before it is sealed; old data stays readable
- Writes: need separate approval; an uncertain write is never auto-retried
- No secrets in logs, files or commits
- Protocol/vendor code lives in adapters, not in the shared core

## Not now
Web UI, ML/classifiers, Nexo/cloud, compliance certification.
