// The real-engine walk's world: a fresh Kyubi (first run not done), a local TLS MQTT broker with
// a user and password, and a Sparkplug B publisher sending EXAMPLE names only. Node only, so it
// runs on Windows and Linux. Paths come from the environment:
//   KYUBI_E2E_PROGRAM  a program folder: kyubi[.exe] and adapters/catalog.toml (default: made here)
//   KYUBI_E2E_DIR      the scratch folder (default: a new temp folder)
//   KYUBI_E2E_MOSQUITTO, KYUBI_E2E_MOSQUITTO_PASSWD, KYUBI_E2E_MOSQUITTO_PUB, KYUBI_E2E_OPENSSL
//                      the tools (default: found on PATH)
// `start()` returns { url, code, ca, broker: { host, port, user, password }, stop() }.
import { spawn, spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { createServer as createHttpServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { sparkplugPayload } from './sparkplug.mjs';

const EXE = process.platform === 'win32' ? '.exe' : '';

export function step(text) {
  console.log(`[e2e-real] ${new Date().toISOString().slice(11, 19)} ${text}`);
}

function tool(env, name) {
  const given = process.env[env];
  if (given) {
    if (!existsSync(given)) throw new Error(`${env}=${given} does not exist`);
    return given;
  }
  const finder = process.platform === 'win32' ? 'where' : 'which';
  const found = spawnSync(finder, [name], { encoding: 'utf8' });
  const path = found.status === 0 ? found.stdout.split(/\r?\n/)[0].trim() : '';
  if (!path) throw new Error(`${name} is not installed: install it or set ${env} to its path`);
  return path;
}

function run(command, args, options = {}) {
  const done = spawnSync(command, args, { encoding: 'utf8', ...options });
  if (done.status !== 0) throw new Error(`${command} ${args.join(' ')} failed (${done.status}): ${(done.stderr || done.stdout || '').trim().slice(-800)}`);
  return done.stdout;
}

async function freePort() {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => { const { port } = server.address(); server.close(() => resolve(port)); });
  });
}

async function until(what, check, seconds) {
  const end = Date.now() + seconds * 1000;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > end) throw new Error(`timed out after ${seconds} s waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 250));
  }
}

/** A CA and a broker certificate for 127.0.0.1 / localhost, made by openssl. */
function certificates(dir, openssl) {
  const at = (n) => join(dir, n);
  run(openssl, ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2', '-subj', '/CN=Kyubi e2e test CA',
    '-keyout', at('ca.key'), '-out', at('ca.pem')]);
  run(openssl, ['req', '-newkey', 'rsa:2048', '-nodes', '-subj', '/CN=localhost', '-keyout', at('broker.key'), '-out', at('broker.csr')]);
  writeFileSync(at('san.cnf'), 'subjectAltName=IP:127.0.0.1,DNS:localhost\n');
  run(openssl, ['x509', '-req', '-in', at('broker.csr'), '-CA', at('ca.pem'), '-CAkey', at('ca.key'), '-CAcreateserial',
    '-days', '2', '-extfile', at('san.cnf'), '-out', at('broker.pem')]);
  return { ca: at('ca.pem'), cert: at('broker.pem'), key: at('broker.key') };
}

/** A local webhook receiver: keeps every JSON body posted to it (test data only). */
async function receiver() {
  const bodies = [];
  const server = createHttpServer((request, response) => {
    let text = '';
    request.on('data', (chunk) => { text += chunk; });
    request.on('end', () => {
      try { bodies.push(JSON.parse(text)); } catch { bodies.push({ unreadable: text.slice(0, 2000) }); }
      response.writeHead(200, { 'content-type': 'application/json' });
      response.end('{}');
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  return { url: `http://127.0.0.1:${port}/events`, bodies, stop: () => server.close() };
}

/** Whether the webhook received a readable record of `point` with a value and a time. */
export function typedAt(bodies, point) {
  const values = ['value_f64', 'value_i64', 'value_u64', 'value_bool', 'value_text'];
  const of = bodies.map((b) => b?.readable).filter((r) => r && r.point === point);
  if (of.length === 0) return `no readable record of ${point} (records: ${bodies.length}, kinds: ${[...new Set(bodies.map((b) => b?.readable?.kind))].join(',')})`;
  const typed = of.find((r) => values.some((v) => r[v] !== null && r[v] !== undefined && !(v === 'value_text' && String(r[v]).startsWith('{'))) && r.source_time_ms !== null);
  return typed ? null : `${point}: no typed value with a source time in ${of.length} records`;
}

/** The Sparkplug B publisher: NBIRTH, DBIRTH, then a DDATA every second, EXAMPLE names only. */
function publisher(pub, broker, ca) {
  const group = 'ExampleGroup';
  const node = 'example-node';
  const device = 'ExamplePump1';
  const base = ['-h', '127.0.0.1', '-p', String(broker.port), '-u', broker.user, '-P', broker.password, '--cafile', ca, '-q', '1'];
  const send = (topic, payload) => {
    const done = spawnSync(pub, [...base, '-t', topic, '-s'], { input: payload });
    if (done.status !== 0) step(`publish to ${topic} failed: ${String(done.stderr).trim()}`);
  };
  let seq = 0;
  const next = () => { const s = seq; seq = (seq + 1) % 256; return s; };
  const metrics = (value) => [
    { name: 'Speed', alias: 1, datatype: 10, value },
    { name: 'Pressure', alias: 2, datatype: 10, value: value / 300 },
  ];
  const birth = () => {
    send(`spBv1.0/${group}/NBIRTH/${node}`, sparkplugPayload({ seq: next(), metrics: [{ name: 'bdSeq', datatype: 8, value: 0 }] }));
    send(`spBv1.0/${group}/DBIRTH/${node}/${device}`, sparkplugPayload({ seq: next(), metrics: metrics(1480) }));
  };
  birth();
  let n = 0;
  const timer = setInterval(() => {
    n += 1;
    // A late subscriber learns the names from births: births again now and then.
    if (n % 10 === 0) birth();
    send(`spBv1.0/${group}/DDATA/${node}/${device}`,
      sparkplugPayload({ seq: next(), metrics: metrics(1480 + (n % 20)).map(({ alias, datatype, value }) => ({ alias, datatype, value })) }));
  }, 1000);
  return { group, node, device, stop: () => clearInterval(timer) };
}

export async function start() {
  const dir = process.env.KYUBI_E2E_DIR ?? mkdtempSync(join(tmpdir(), 'kyubi-e2e-'));
  mkdirSync(dir, { recursive: true });
  const program = process.env.KYUBI_E2E_PROGRAM;
  if (!program || !existsSync(join(program, `kyubi${EXE}`)) || !existsSync(join(program, 'adapters', 'catalog.toml'))) {
    throw new Error('KYUBI_E2E_PROGRAM must name a folder with kyubi and adapters/catalog.toml (tools/e2e-real/README.md)');
  }
  const kyubi = join(program, `kyubi${EXE}`);
  const mosquitto = tool('KYUBI_E2E_MOSQUITTO', 'mosquitto');
  const passwd = tool('KYUBI_E2E_MOSQUITTO_PASSWD', 'mosquitto_passwd');
  const pub = tool('KYUBI_E2E_MOSQUITTO_PUB', 'mosquitto_pub');
  const openssl = tool('KYUBI_E2E_OPENSSL', 'openssl');
  const children = [];
  const stop = () => { for (const c of children.reverse()) { try { c.stop ? c.stop() : c.kill(); } catch { /* gone */ } } };
  try {
    step(`fresh folder ${dir}`);
    const certs = certificates(dir, openssl);
    const broker = { host: '127.0.0.1', port: await freePort(), user: 'example-user', password: 'example-password-1' };
    writeFileSync(join(dir, 'passwords'), '');
    run(passwd, ['-b', join(dir, 'passwords'), broker.user, broker.password]);
    writeFileSync(join(dir, 'mosquitto.conf'), [
      `listener ${broker.port} 127.0.0.1`, `cafile ${certs.ca}`, `certfile ${certs.cert}`, `keyfile ${certs.key}`,
      'allow_anonymous false', `password_file ${join(dir, 'passwords')}`, '',
    ].join('\n'));
    // mosquitto started as root drops to its own account: it must read the test folder (test data only).
    if (process.platform !== 'win32') {
      chmodSync(dir, 0o755);
      for (const f of readdirSync(dir)) chmodSync(join(dir, f), 0o644);
    }
    const mq = spawn(mosquitto, ['-c', join(dir, 'mosquitto.conf')], { stdio: ['ignore', 'ignore', 'pipe'] });
    children.push(mq);
    await until('the broker', async () => spawnSync(pub, ['-h', '127.0.0.1', '-p', String(broker.port), '-u', broker.user,
      '-P', broker.password, '--cafile', certs.ca, '-t', 'e2e/ready', '-m', 'x']).status === 0, 20);
    step(`broker on 127.0.0.1:${broker.port} (TLS, user and password)`);

    const data = join(dir, 'data');
    const settings = join(dir, 'settings');
    mkdirSync(data, { recursive: true });
    mkdirSync(settings, { recursive: true });
    const config = join(settings, 'kyubi.toml');
    writeFileSync(config, `[edge]\nid = "example-edge"\nstate_dir = ${JSON.stringify(data)}\nlog_dir = ${JSON.stringify(join(data, 'raw'))}\n`);
    run(kyubi, ['--config', config, 'first-run', 'prepare']);
    const port = Number(/bind\s*=\s*"[^"]*:(\d+)"/.exec(readFileSync(join(settings, 'front-door.toml'), 'utf8'))?.[1] ?? 0);
    if (!port) throw new Error('the front door settings name no port');
    run(kyubi, ['--config', config, 'adapters', 'bundled', '--set', 'native-mqtt-in,kyubi-mqtt-json,native-webhook']);
    step('first run prepared; MQTT and Sparkplug B in, MQTT out and Webhook installed');
    const engine = spawn(kyubi, ['--config', config, 'run'], { stdio: ['ignore', 'pipe', 'pipe'], cwd: dir });
    let tail = '';
    const keep = (b) => { tail = (tail + b.toString()).slice(-4000); };
    engine.stdout.on('data', keep);
    engine.stderr.on('data', keep);
    children.push(engine);
    const url = `http://127.0.0.1:${port}`;
    const codeFile = join(data, 'first-run-code.txt');
    const code = await until('the one-time code', async () => {
      if (engine.exitCode !== null) throw new Error(`kyubi run ended (${engine.exitCode}): ${tail}`);
      if (!existsSync(codeFile)) return null;
      return /One-time code:\s*([0-9-]+)/.exec(readFileSync(codeFile, 'utf8'))?.[1] ?? null;
    }, 90);
    await until('the front door', async () => { try { return (await fetch(`${url}/v1/first-run`)).status === 200; } catch { return false; } }, 60);
    step(`kyubi run at ${url}; one-time code read from its file`);
    const hook = await receiver();
    children.push(hook);
    step(`webhook receiver at ${hook.url}`);
    const pubber = publisher(pub, broker, certs.ca);
    children.push(pubber);
    step(`Sparkplug publisher: ${pubber.group}/${pubber.node}/${pubber.device} (EXAMPLE names)`);
    return { url, code, ca: certs.ca, broker, device: pubber.device, dir, webhook: { url: hook.url, bodies: () => hook.bodies }, log: () => tail, stop };
  } catch (e) {
    stop();
    throw e;
  }
}
