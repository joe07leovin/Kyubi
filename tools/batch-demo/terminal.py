"""Minimal VT screen observer for the Unix-only rehearsal, not a terminal emulator UI."""
import codecs, fcntl, os, pty, re, select, struct, subprocess, termios, time, unicodedata

screen=[[' ']*160 for _ in range(50)]; row=0;col=0;pending=''; decoder=codecs.getincrementaldecoder('utf-8')('replace')
def feed(data):
 global row,col,pending
 pending+=decoder.decode(data)
 while pending:
  if pending.startswith('\x1b['):
   match=re.match(r'\x1b\[([0-?]*)([ -/]*)([@-~])',pending)
   if not match:return
   params,_,kind=match.groups();pending=pending[len(match[0]):]
   nums=[int(n) if n.isdigit() else 0 for n in params.split(';')]
   if kind in 'Hf':row=max(0,min(49,(nums[0] or 1)-1));col=max(0,min(159,(nums[1] if len(nums)>1 and nums[1] else 1)-1))
   elif kind=='J' and nums[0] in (2,3):screen[:]=[[' ']*160 for _ in range(50)]
   elif kind=='K':screen[row][col:]=[' ']*(160-col)
   elif kind=='A':row=max(0,row-(nums[0] or 1))
   elif kind=='B':row=min(49,row+(nums[0] or 1))
   elif kind=='C':col=min(159,col+(nums[0] or 1))
   elif kind=='D':col=max(0,col-(nums[0] or 1))
   continue
  if pending.startswith('\x1b'):
   if len(pending)<2:return
   pending=pending[2:];continue
  c,pending=pending[0],pending[1:]
  if c=='\r':col=0
  elif c=='\n':row=min(49,row+1)
  elif c>=' ':
   screen[row][col]=c;col=min(159,col+(2 if unicodedata.east_asian_width(c) in 'WF' else 1))

class Terminal:
    def __init__(self, command, evidence, env):
        global screen, row, col, pending, decoder
        screen=[[' ']*160 for _ in range(50)];row=col=0;pending='';decoder=codecs.getincrementaldecoder('utf-8')('replace')
        self.master,slave=pty.openpty()
        fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack('HHHH',50,160,0,0))
        self.process=subprocess.Popen(command,stdin=slave,stdout=slave,stderr=slave,env=env,start_new_session=True)
        os.close(slave);self.log=(evidence/'terminal.raw').open('ab');self.evidence=evidence
    def send(self,text): os.write(self.master,text.encode() if isinstance(text,str) else text)
    def text(self): return '\n'.join(''.join(r) for r in screen)
    def wait(self, text, absent=None, within=20):
        deadline=time.monotonic()+within
        while time.monotonic()<deadline:
            current=self.text()
            if text in current and (absent is None or absent not in current):return
            if self.process.poll() is not None:raise RuntimeError(f'TUI exited {self.process.returncode}')
            if select.select([self.master],[],[],max(0,deadline-time.monotonic()))[0]:
                try:data=os.read(self.master,65536)
                except OSError:break
                self.log.write(data);self.log.flush();feed(data)
        (self.evidence/'last-screen.txt').write_text(self.text())
        raise RuntimeError(f'Missing terminal state {text!r}; see {self.evidence}')
    def close(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:self.process.kill();self.process.wait()
        os.close(self.master);self.log.close()
    def quit(self):
        self.send('q');deadline=time.monotonic()+5
        while self.process.poll() is None and time.monotonic()<deadline:
            if select.select([self.master],[],[],max(0,deadline-time.monotonic()))[0]:
                try:self.log.write(os.read(self.master,65536))
                except OSError:break
        self.process.wait(timeout=2)
        if self.process.returncode:raise RuntimeError('TUI exit failed')
        self.close()
