import sys,json,time,os
for line in sys.stdin:
    request=json.loads(line)
    op=request['operation']
    name=op['op']
    hostile=os.environ.get('HOSTILE_FILE','')
    mode=open(hostile).read().strip() if hostile and os.path.exists(hostile) else ''
    if mode=='noise':
        sys.stderr.write('x'*(10*1024*1024)+'\nlast words: disk on fire\n'); sys.stderr.flush()
    if mode=='dies' and name=='open':
        sys.stderr.write('cannot reach the far side with '+op.get('settings',{}).get('values',{}).get('token','')+' PRIVATE-CREDENTIAL-CANARY\n'); sys.stderr.flush(); sys.exit(3)
    if mode=='huge' and name=='deliver':
        print(json.dumps({'version':1,'request_id':request['request_id'],'outcome':{'result':'rejected','reason':'y'*(32*1024*1024)}}),flush=True); continue
    if mode=='malformed' and name=='deliver':
        print('{not json',flush=True); continue
    if name=='validate': result={'result':'valid'}
    elif name=='open': result={'result':'opened'}
    elif name=='deliver':
        if any(envelope[40]==17 for envelope in op['envelopes']): raise RuntimeError('legacy package received context')
        while os.path.exists(os.environ.get('BLOCK_FILE','')): time.sleep(0.001)
        through=int.from_bytes(bytes(op['envelopes'][-1][:8]),'big')
        result={'result':'delivered','through':through}
    elif name=='maintain': result={'result':'maintained'}
    elif name=='close': result={'result':'closed'}
    else: result={'result':'failed'}
    print(json.dumps({'version':1,'request_id':request['request_id'],'outcome':result}),flush=True)
    if name=='close': break
