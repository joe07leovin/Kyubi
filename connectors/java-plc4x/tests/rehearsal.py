from pathlib import Path
import runpy
import argparse, json, os, shutil, subprocess, sys, time, uuid
root=Path(__file__).resolve().parents[3]
docker=shutil.which('docker')
if docker is None: raise RuntimeError('Docker CLI is required for this explicit simulator rehearsal')
parser=argparse.ArgumentParser(description='Disposable PLC4X jar/package/host Modbus rehearsal; never a production endpoint')
parser.add_argument('--image',required=True,help='Already-pulled, digest-pinned Java build/test image')
image=parser.parse_args().image
if '@sha256:' not in image: raise ValueError('Use an explicit image digest')
jar=root/'connectors/java-plc4x/target/kyubi-plc4x-java-0.1.0.jar'
def run(args,**kwargs):
 r=subprocess.run(args,capture_output=True,**kwargs)
 if r.returncode: raise RuntimeError(str(args[:3])+': '+r.stderr.decode(errors='replace')[-1200:])
 return r.stdout
with runpy.run_path(str(root/'tools/smoke/storage.py'))['temporary_evidence']('plc4x-r3-') as fixture:
 wire='\n'.join(json.dumps({'version':3,'request_id':i,'operation':{'kind':op}}) for i,op in [(1,'describe'),(2,'close')])+'\n'
 output=run([docker,'run','--pull','never','--rm','-i','--network','none','--mount',f'type=bind,source={jar},target=/bridge.jar,readonly','--entrypoint','java',image,'-jar','/bridge.jar','--request-bytes','65536','--reply-bytes','65536','--json-depth','32'],input=wire.encode(),timeout=40)
 replies=[json.loads(line) for line in output.decode().splitlines()]
 assert len(replies)==2 and replies[1]['result']['kind']=='closed'
 describe=fixture/'describe.json'
 describe.write_text(json.dumps(replies[0]),encoding='utf-8')
 package=fixture/'package'
 run([sys.executable,str(root/'connectors/java-plc4x/package.py'),'--jar',str(jar),'--describe',str(describe),'--out',str(package)])
 config=fixture/'channels.toml'
 config.write_text(runpy.run_path(str(root/'tools/configuration.py'))['document']('plc4x-rehearsal',fixture/'state',fixture/'raw'),encoding='utf-8')
 kyubi=[str(root/'target/debug/kyubi.exe'),'--config',str(config),'adapters']
 review=json.loads(run(kyubi+['review',str(package),'--json']))
 receipt=json.loads(run(kyubi+['install',str(package),'--confirm',review['review'],'--trust-code','--json']))
 listed=json.loads(run(kyubi+['list','--json']))
 assert listed==[receipt]
 receipt_path=fixture/'receipt.json'
 receipt_path.write_text(json.dumps(receipt),encoding='utf-8')
 managed=fixture/'state/adapter-packages/objects'/receipt['digest']/'bridge.jar'
 assert managed.is_file()
 owned=uuid.uuid4().hex
 network='kyubi-plc4x-r3-'+owned
 server='kyubi-modbus-r3-'+owned
 child='kyubi-source-r3-'+owned
 network_created=False
 try:
  run([docker,'network','create',network]);network_created=True
  run([docker,'run','--pull','never','--rm','-d','--name',server,'--network',network,'--network-alias','kyubi-modbus-fixture','--mount',f'type=bind,source={root / "connectors/java-plc4x/src/test/ModbusFixture.java"},target=/ModbusFixture.java,readonly','--entrypoint','java',image,'/ModbusFixture.java','1502'])
  deadline=time.monotonic()+30
  while b'fixture ready' not in run([docker,'logs',server]):
   if time.monotonic()>deadline:raise RuntimeError('Fixture readiness timeout')
   time.sleep(.2)
  env=os.environ.copy()
  env.update(CARGO_INCREMENTAL='0',CARGO_BUILD_JOBS='2',KYUBI_SKIP_DOCKER_TESTS='1',KYUBI_PLC4X_RECEIPT=str(receipt_path),KYUBI_PLC4X_DOCKER=docker,KYUBI_PLC4X_JAR=str(managed),KYUBI_PLC4X_NETWORK=network,KYUBI_PLC4X_IMAGE=image,KYUBI_PLC4X_CONTAINER=child)
  with (fixture/'host-test.log').open('wb') as log:
   r=subprocess.run(['cargo','test','--locked','--offline','-p','kyubi-connectors','--test','main','--','package_driver_host::','--nocapture'],env=env,cwd=root,stdout=log,stderr=subprocess.STDOUT)
  if r.returncode:raise RuntimeError('Host test failed; see '+str(fixture/'host-test.log'))
  print('PASS actual jar describe/close, CLI review/install/reopen and Rust-host Modbus read/close; fixture:',fixture)
 finally:
  for name in [child,server]:subprocess.run([docker,'rm','-f','-v',name],capture_output=True)
  if network_created:subprocess.run([docker,'network','rm',network],capture_output=True)
