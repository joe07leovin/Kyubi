"""Illustrative batch process; signals are observations, never plant commands."""
import argparse
import asyncio
import json
import logging
import time
from pathlib import Path
from asyncua import Server, ua

PHASES = ("Fill", "Heat", "Mix", "Discharge", "Idle")

def values(elapsed, unit, phase_seconds):
    offset = ((int(unit[1:]) - 200) // 100) * phase_seconds * 1.5
    position = elapsed + offset
    step = int(position / phase_seconds)
    index = step % len(PHASES)
    fraction = position % phase_seconds / phase_seconds
    fill = index == 0
    heat = index == 1
    mix = index == 2
    discharge = index == 3
    level = .3 + 3 * fraction if fill else 3.3 if heat or mix else 3.3 - 3 * fraction if discharge else .3
    temperature = 25 if fill or index == 4 else 25 + 45 * fraction if heat else 70
    return {
        "feed_level": 4.5 - 3 * fraction if fill else 1.5 if index < 4 else 1.5 + 3 * fraction,
        "feed_temperature": 25., "pump_running": fill,
        "pump_speed": 1450. if fill else 0., "pump_pressure": 1.8 if fill else .1,
        "reactor_level": level, "reactor_temperature": temperature,
        "reactor_pressure": .1 + (temperature - 25) / 100,
        "agitator_speed": 180. if heat or mix else 0., "discharge_open": discharge,
        "batch_id": f"{unit}-B{step // len(PHASES) + 1:04}",
        "recipe": "Buffer-A" if unit == "U200" else "Buffer-B", "phase": PHASES[index],
        "ambiguous": temperature + (5 if heat else 0), "spare": 0.,
    }

async def main(phase_seconds, signals_path, port):
    logging.basicConfig(level=logging.ERROR)
    specs = json.loads(signals_path.read_text())
    server = Server()
    await server.init()
    server.set_endpoint(f"opc.tcp://127.0.0.1:{port}")
    server.set_security_policy([ua.SecurityPolicyType.NoSecurity])
    ns = await server.register_namespace("urn:selvedge:demo:batch")
    def nid(value):
        return ua.NodeId(value, ns)
    plant = await server.nodes.objects.add_object(nid("Plant"), "Plant")
    area = await plant.add_object(nid("Mixing"), "Mixing Area")
    units, equipment, signals = {}, {}, []
    for spec in specs:
        unit, asset = spec["unit"], spec["equipment"]
        if unit not in units:
            units[unit] = await area.add_object(nid(unit), unit)
        identity = (unit, asset)
        if identity not in equipment:
            equipment[identity] = await units[unit].add_object(nid(unit + "." + asset), asset)
        initial = values(0, unit, phase_seconds)[spec["key"]]
        if spec["encoding"] == "f64be":
            initial = float(initial)
        variable = await equipment[identity].add_variable(nid(spec["address"]), spec["name"], initial)
        if spec["uom"]:
            eu = ua.EUInformation(DisplayName=ua.LocalizedText(spec["uom"]))
            await variable.add_property(nid(spec["address"] + ".EU"), ua.QualifiedName("EngineeringUnits", 0), eu)
            await variable.add_property(nid(spec["address"] + ".Range"), ua.QualifiedName("EURange", 0), ua.Range(Low=float(spec["low"]), High=float(spec["high"])))
        signals.append((variable, spec))
    async with server:
        print(f"READY: {len(units)} batch lines, {len(signals)} signals, OPC UA port {port}", flush=True)
        start = time.monotonic()
        previous = None
        while True:
            elapsed = time.monotonic() - start
            snapshot = {u: values(elapsed, u, phase_seconds) for u in units}
            phases = tuple(snapshot[u]["phase"] for u in units)
            if phases != previous:
                print(" | ".join(f"{u}: {v['batch_id']} {v['phase']}" for u,v in snapshot.items()), flush=True)
                previous = phases
            for variable, spec in signals:
                value = snapshot[spec["unit"]][spec["key"]]
                await variable.write_value(float(value) if spec["encoding"] == "f64be" else value)
            await asyncio.sleep(1)

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--phase-seconds", type=float, default=30)
    parser.add_argument("--signals", type=Path, default=Path(__file__).with_name("signals.json"))
    parser.add_argument("--port", type=int, default=50020)
    args = parser.parse_args()
    if args.phase_seconds <= 0:
        parser.error("phase duration must be positive")
    try:
        asyncio.run(main(args.phase_seconds, args.signals, args.port))
    except KeyboardInterrupt:
        pass
