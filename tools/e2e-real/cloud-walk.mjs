// The cloud walk's world (docs/reviews/cloud-walk-2026-11-25): a fresh Kyubi (first run not
// done), a local Mosquitto with a user and password, a simulated Sparkplug B edge node that sends
// DDATA only (no births) on EXAMPLE paths at about ten values a second, and a local PostgreSQL the
// walk is given (it is not started here). Test data only.
//   KYUBI_E2E_PROGRAM  a program folder: kyubi and adapters/catalog.toml (native-mqtt-in,
//                      native-postgres)
//   KYUBI_E2E_DIR      the scratch folder (default: a new temp folder)
//   KYUBI_WALK_PG      host:port/database of the local PostgreSQL (default 127.0.0.1:55432/example_plant)
//   KYUBI_WALK_PG_USER, KYUBI_WALK_PG_PASSWORD  its writer (default example_writer / example-writer-1)
import { spawn, spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { createConnection, createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { sparkplugPayload } from './sparkplug.mjs';
import { step } from './launch.mjs';

export { step };

function which(name) {
  const found = spawnSync('which', [name], { encoding: 'utf8' });
  const path = found.status === 0 ? found.stdout.trim() : '';
  if (!path) throw new Error(`${name} is not installed`);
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

/** The EXAMPLE paths: Sparkplug group, edge node and device, then each metric's name. */
export const GROUP = 'Group';
export const NODE = 'SiteA';
export const DEVICE = 'PLC1';
export const METRICS = [
  { name: 'AREA3/DEV1/PV', value: (n) => 42 + Math.sin(n / 10) * 3 },
  { name: 'AREA3/DEV1/busVoltage', value: (n) => 400 + (n % 7) * 0.5 },
  { name: 'AREA3/DEV1/frequency', value: (n) => 50 + Math.sin(n / 25) * 0.05 },
  { name: 'AREA5/DEV2/actuDayRunTime', value: (n) => 3600 + n * 0.5 },
  { name: 'AREA5/pHValue', value: (n) => 7.1 + Math.sin(n / 15) * 0.2 },
];
/** A tag as Kyubi names it: group/node/device/metric. */
export const TAGS = METRICS.map((m) => `${GROUP}/${NODE}/${DEVICE}/${m.name}`);

/** MQTT 3.1.1 framing (only what the publisher sends). */
const mqttString = (text) => { const b = Buffer.from(text, 'utf8'); return Buffer.concat([Buffer.from([b.length >> 8, b.length & 255]), b]); };
function mqttPacket(type, body) {
  const length = [];
  let n = body.length;
  do { let byte = n % 128; n = Math.floor(n / 128); if (n > 0) byte |= 128; length.push(byte); } while (n > 0);
  return Buffer.concat([Buffer.from([type, ...length]), body]);
}

/** The simulated edge node: one MQTT connection that stays open (as an edge node's does), one
 *  DDATA every 500 ms with all five metrics by name, never a birth; QoS 0; a ping every 20 s. */
function publisher(broker) {
  const connect = Buffer.concat([mqttString('MQTT'), Buffer.from([4, 0b1100_0010, 0, 60]),
    mqttString('example-edge-node'), mqttString(broker.user), mqttString(broker.password)]);
  let socket = null;
  let stopped = false;
  // Connected again whenever the broker closes it (said once each time).
  const open = () => {
    if (stopped) return;
    socket = createConnection({ host: '127.0.0.1', port: broker.port });
    socket.write(mqttPacket(0x10, connect));
    socket.on('error', (e) => { step(`publisher: ${e.message}`); });
    socket.on('close', () => {
      if (stopped) return;
      step('publisher: the broker closed the connection; connecting again');
      setTimeout(open, 500);
    });
  };
  open();
  let seq = 0;
  let n = 0;
  const topic = mqttString(`spBv1.0/${GROUP}/DDATA/${NODE}/${DEVICE}`);
  const timer = setInterval(() => {
    n += 1;
    const payload = sparkplugPayload({ seq, metrics: METRICS.map((m) => ({ name: m.name, datatype: 10, value: m.value(n) })) });
    seq = (seq + 1) % 256;
    if (socket !== null && !socket.destroyed) socket.write(mqttPacket(0x30, Buffer.concat([topic, payload])));
  }, 500);
  const ping = setInterval(() => { if (socket !== null && !socket.destroyed) socket.write(Buffer.from([0xc0, 0])); }, 20000);
  return { stop: () => { stopped = true; clearInterval(timer); clearInterval(ping); socket?.end(Buffer.from([0xe0, 0])); } };
}

export function database() {
  const [hostPort, name] = (process.env.KYUBI_WALK_PG ?? '127.0.0.1:55432/example_plant').split('/');
  const [host, port] = hostPort.split(':');
  return { host, port: Number(port), name, user: process.env.KYUBI_WALK_PG_USER ?? 'example_writer', password: process.env.KYUBI_WALK_PG_PASSWORD ?? 'example-writer-1' };
}

/** A psql query on the walk's database; its rows as text, `|` between columns. */
export function psql(sql) {
  const db = database();
  return run(which('psql'), ['-h', db.host, '-p', String(db.port), '-U', db.user, '-d', db.name, '-At', '-c', sql], { env: { ...process.env, PGPASSWORD: db.password } });
}

export async function start() {
  const dir = process.env.KYUBI_E2E_DIR ?? mkdtempSync(join(tmpdir(), 'kyubi-walk-'));
  mkdirSync(dir, { recursive: true });
  const program = process.env.KYUBI_E2E_PROGRAM;
  if (!program || !existsSync(join(program, 'kyubi')) || !existsSync(join(program, 'adapters', 'catalog.toml'))) {
    throw new Error('KYUBI_E2E_PROGRAM must name a folder with kyubi and adapters/catalog.toml');
  }
  const kyubi = join(program, 'kyubi');
  const children = [];
  const stop = () => { for (const c of children.reverse()) { try { c.stop ? c.stop() : c.kill(); } catch { /* gone */ } } };
  try {
    step(`fresh folder ${dir}`);
    // Empty the walk's database: every table the output made in an earlier walk goes, unless
    // KYUBI_WALK_KEEP_DB=1: then the tables an earlier output made are kept (an upgrade).
    if (process.env.KYUBI_WALK_KEEP_DB !== '1') psql("DO $$ DECLARE t text; BEGIN FOR t IN SELECT viewname FROM pg_views WHERE schemaname = current_schema() LOOP EXECUTE format('DROP VIEW IF EXISTS %I CASCADE', t); END LOOP; FOR t IN SELECT tablename FROM pg_tables WHERE schemaname = current_schema() LOOP EXECUTE format('DROP TABLE IF EXISTS %I CASCADE', t); END LOOP; END $$;");
    const broker = { host: '127.0.0.1', port: await freePort(), user: 'example-user', password: 'example-password-1' };
    const passwords = join(dir, 'passwords');
    writeFileSync(passwords, '');
    run(which('mosquitto_passwd'), ['-b', passwords, broker.user, broker.password]);
    writeFileSync(join(dir, 'mosquitto.conf'), [`listener ${broker.port} 127.0.0.1`, 'allow_anonymous false', `password_file ${passwords}`, ''].join('\n'));
    chmodSync(dir, 0o755);
    chmodSync(passwords, 0o644);
    const mq = spawn(which('mosquitto'), ['-c', join(dir, 'mosquitto.conf')], { stdio: ['ignore', 'ignore', 'pipe'] });
    children.push(mq);
    const pub = which('mosquitto_pub');
    await until('the broker', async () => spawnSync(pub, ['-h', '127.0.0.1', '-p', String(broker.port), '-u', broker.user, '-P', broker.password, '-t', 'walk/ready', '-m', 'x']).status === 0, 20);
    step(`Mosquitto on 127.0.0.1:${broker.port} (user and password, no TLS)`);

    const data = join(dir, 'data');
    const settings = join(dir, 'settings');
    mkdirSync(data, { recursive: true });
    mkdirSync(settings, { recursive: true });
    const config = join(settings, 'kyubi.toml');
    writeFileSync(config, `[edge]\nid = "example-edge"\nstate_dir = ${JSON.stringify(data)}\nlog_dir = ${JSON.stringify(join(data, 'raw'))}\n`);
    run(kyubi, ['--config', config, 'first-run', 'prepare']);
    const port = Number(/bind\s*=\s*"[^"]*:(\d+)"/.exec(readFileSync(join(settings, 'front-door.toml'), 'utf8'))?.[1] ?? 0);
    if (!port) throw new Error('the front door settings name no port');
    run(kyubi, ['--config', config, 'adapters', 'bundled', '--set', 'native-mqtt-in,native-postgres']);
    step('first run prepared; MQTT and Sparkplug B in, PostgreSQL out installed');
    // The PostgreSQL output's login is the shipped default reference: env:KYUBI_DATABASE_USER and
    // env:KYUBI_DATABASE_PASSWORD, the walk database's writer (test data only).
    const db = database();
    const engine = spawn(kyubi, ['--config', config, 'run'], {
      stdio: ['ignore', 'pipe', 'pipe'],
      cwd: dir,
      env: { ...process.env, KYUBI_DATABASE_USER: db.user, KYUBI_DATABASE_PASSWORD: db.password },
    });
    let tail = '';
    const keep = (b) => { tail = (tail + b.toString()).slice(-6000); };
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
    step(`kyubi run at ${url}`);
    children.push(publisher(broker));
    step(`simulated edge node: spBv1.0/${GROUP}/DDATA/${NODE}/${DEVICE}, ${METRICS.length} metrics every 500 ms, no births`);
    return { url, code, broker, database: database(), dir, log: () => tail, stop };
  } catch (e) {
    stop();
    throw e;
  }
}
