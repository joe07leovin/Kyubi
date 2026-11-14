import sys,json,time,os
for line in sys.stdin:
    request=json.loads(line)
    op=request['operation']
    name=op['op']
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
