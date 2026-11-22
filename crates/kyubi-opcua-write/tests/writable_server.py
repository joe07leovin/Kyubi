"""A tiny writable OPC UA server for the write driver's test: no security, loopback only.

Prints `READY <port>` once serving, then `WRITTEN <name> <value>` for each value a client
writes (polled), until its stdin closes. Never a product server."""
import asyncio
import socket
import sys


async def main():
    from asyncua import Server, ua

    server = Server()
    await server.init()
    with socket.socket() as candidate:
        candidate.bind(("127.0.0.1", 0))
        port = candidate.getsockname()[1]
    server.set_endpoint(f"opc.tcp://127.0.0.1:{port}")
    server.set_security_policy([ua.SecurityPolicyType.NoSecurity])
    index = await server.register_namespace("urn:kyubi:write-test")
    plant = await server.nodes.objects.add_object(ua.NodeId("Plant", index), "Plant")
    nodes = {}
    for name, value, kind in [
        ("SpeedSP", 0, ua.VariantType.Int16),
        ("TempSP", 0.0, ua.VariantType.Float),
        ("Enable", False, ua.VariantType.Boolean),
    ]:
        node = await plant.add_variable(ua.NodeId(name, index), name, ua.Variant(value, kind))
        await node.set_writable()
        nodes[name] = (node, value)
    async with server:
        print(f"READY {port}", flush=True)
        loop = asyncio.get_running_loop()
        closed = loop.run_in_executor(None, sys.stdin.read)
        while not closed.done():
            for name, (node, last) in list(nodes.items()):
                value = await node.read_value()
                if value != last:
                    print(f"WRITTEN {name} {value}", flush=True)
                    nodes[name] = (node, value)
            await asyncio.sleep(0.05)


asyncio.run(main())
