# Choose how the write gateway reaches a machine

The write gateway is like a bank teller: it checks who asks, who approves, keeps the
ledger, and never pays twice. How the money actually travels (a courier, a wire
transfer) is a separate service it hires. Kyubi's gateway now hires its "couriers" as
installed packages: one that writes OPC UA, one that sends Sparkplug B commands
(NCMD/DCMD), and one that carries requests and results over MQTT. You install and
review them like any other adapter, and the gateway names the exact version and
digest it trusts. The gateway itself knows no protocol.

This page proves the gateway takes a Sparkplug B driver package and its settings,
and refuses bad ones, without touching any machine. Simulator only: the real
plant's policy allows no writes.

## Try it

In PowerShell at the checkout root (use your Python 3.11+ path if different):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p kyubi-bin --bin kyubi -p kyubi-gateway -p kyubi-sparkplug-write -p kyubi-command-mqtt
$demo = Join-Path $env:TEMP ('kyubi-writer-' + [guid]::NewGuid())
New-Item -ItemType Directory $demo | Out-Null
$config = Join-Path $demo 'channels.toml'
& $python -c "import runpy,sys; from pathlib import Path; h=runpy.run_path('tools/configuration.py'); p=Path(sys.argv[1]); p.write_text(h['document']('writer-demo',p.parent/'state'),encoding='utf-8')" $config
$env:KYUBI_DEMO_BINARY = (Resolve-Path target/debug/kyubi.exe).Path
& $python tools/package_demo.py --config $config --executable target/debug/kyubi-sparkplug-write.exe --name driver
& $python tools/package_demo.py --config $config --executable target/debug/kyubi-command-mqtt.exe --name intake
```

Expect two lines, `INSTALLED adapter=kyubi-sparkplug-write version=0.1.0 digest=...`
and `INSTALLED adapter=kyubi-command-mqtt version=0.1.0 digest=...`. Put those two
digests into the gateway's configuration, with the Sparkplug metric the target
writes:

```powershell
$driver = Read-Host 'driver digest'
$intake = Read-Host 'intake digest'
$state = (Join-Path $demo 'state') -replace '\\','/'
$root = $demo -replace '\\','/'
@"
[sparkplug_write]
client_id = "kyubi-writer-demo"
[sparkplug_write.metrics."pump-1/speed_sp"]
group = "plant"
node = "edge01"
device = "pump-1"
metric = "Setpoints/speed"
datatype = "Int16"
"@ | Set-Content -Encoding utf8 (Join-Path $demo 'sparkplug-write.toml')
@"
edge = "writer-demo"
write_dir = "$root/state/write"
raw_dir = "$root/state/raw"
packages = "$state"
driver_dir = "$root/driver-state"
kill_switch = "$root/kill-switch"
acknowledge_insecure_simulator = true
gateway_user = "gateway"
username = "env:KYUBI_GATEWAY_MQTT_USERNAME"
password = "env:KYUBI_GATEWAY_MQTT_PASSWORD"
requesters = ["consumer-a"]
approvers = ["operator-b"]
[driver]
adapter = "kyubi-sparkplug-write"
version = "0.1.0"
digest = "$driver"
settings = "$root/sparkplug-write.toml"
[intake]
adapter = "kyubi-command-mqtt"
version = "0.1.0"
digest = "$intake"
[intake.settings]
broker_host = "127.0.0.1"
broker_port = 1883
[[points]]
alias = "speed-sp"
device = "pump-1"
endpoint = "127.0.0.1:1883"
address = "pump-1/speed_sp"
minimum = -100
maximum = 100
max_step = 10
ttl_ms = 30000
observation_age_ms = 60000
write_timeout_ms = 5000
confirmation_timeout_ms = 5000
"@ | Set-Content -Encoding utf8 (Join-Path $demo 'gateway.toml')
target/debug/kyubi-gateway.exe --config (Join-Path $demo 'gateway.toml') --describe
```

Expect one line of JSON with `"targets":["speed-sp"]`, a `policyDigest`, and under
`operatingPolicy.settings."speed-sp"` the driver's own reading of its settings:
`"metric":{"datatype":"Int16","device":"pump-1","group":"plant","metric":"Setpoints/speed","node":"edge01"}`
and, under `values`, `"client_id":"kyubi-writer-demo"` with the other session values at their defaults. Nothing was connected: describing opens the
driver package (it checks its settings) but no broker, device or write log.

## When it goes wrong

- A setting the driver does not know, for example `unknown = 1` under
  `[sparkplug_write]`: describe stops with
  `target speed-sp: package refused its settings: unknown setting unknown`.
- A digest that is not the installed one: `Pinned adapter package is unavailable`.
- The intake package pinned as the driver: `pinned package kyubi-command-mqtt is not a gateway Write package`.
- A driver that hangs, crashes or answers rubbish while running: that one command is
  `Uncertain` (it may have reached the machine), is never sent again, and the next
  command starts a fresh driver process.
