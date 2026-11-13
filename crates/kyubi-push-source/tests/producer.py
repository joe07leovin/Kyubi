"""Owned loopback sender. Retry the same bytes until the receiver confirms the handoff."""
from http.client import HTTPConnection
from pathlib import Path
import socket
import sys
import time
import tomllib


def main(specification):
    data=tomllib.loads(Path(specification).read_text())
    port=int(sys.argv[1])
    if not port:
        with socket.socket() as listener:
            listener.bind(('127.0.0.1',0));port=listener.getsockname()[1]
    print('READY 127.0.0.1:'+str(port),flush=True)
    number=1
    while True:
        payload=data['producer_body'].replace('{number}',str(number)).replace('{time_ms}',str(data['time_base_ms']+number)).replace('{time_ns}',str((data['time_base_ms']+number)*1_000_000)).encode()
        connection=HTTPConnection('127.0.0.1',port,timeout=data['producer_timeout_ms']/1000)
        try:
            connection.request('POST',data['path'],payload,{'Content-Type':data['content_type']})
            response=connection.getresponse();response.read(data['response_bytes'])
            if 200<=response.status<300:
                number+=1
        except OSError:
            pass
        finally:
            connection.close()
        time.sleep(data['producer_interval_ms']/1000)
