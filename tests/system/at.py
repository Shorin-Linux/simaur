# tty.py [-t seconds] <pairs "text=answer" …> -- <command…>: runs it at a terminal of its own, and answers once a text shows. "^C" and the like are keys. "@KILL" kills it. Prints what was shown, and "code N".
import os, pty, sys, select, time, signal, re
a = sys.argv[1:]; limit = 600
if a[0] == '-t': limit = float(a[1]); a = a[2:]
i = a.index('--'); pairs = [tuple(p.rsplit('=', 1)) for p in a[:i]]; cmd = a[i+1:]
pid, fd = pty.fork()
if pid == 0: os.execvp(cmd[0], cmd)
import fcntl, termios, struct
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack('HHHH', 50, 160, 0, 0))
seen, at, end = b'', 0, time.time() + limit
while time.time() < end:
    r, _, _ = select.select([fd], [], [], .2)
    if r:
        try: b = os.read(fd, 65536)
        except OSError: break
        if not b: break
        seen += b
    if pairs and pairs[0][0].encode() in seen[at:]:
        at = len(seen); t, k = pairs.pop(0); time.sleep(.5)
        if k.startswith('@SLEEP'): time.sleep(float(k[6:].split(',')[0])); k = k.split(',', 1)[1]
        if k == '@KILL': os.kill(pid, signal.SIGKILL)
        elif k == '@TERM': os.kill(pid, signal.SIGTERM)
        elif k == '@HUP': os.close(fd); fd = -1; break
        else: os.write(fd, bytes([ord(k[1]) - 64]) if k.startswith('^') else (k + '\n').encode())
else: print('TIME IS UP'); os.kill(pid, signal.SIGKILL)
_, s = os.waitpid(pid, 0)
print(re.sub(r'\x1b\[[0-9;?]*[A-Za-z]', '', seen.decode(errors='replace')).replace('\r\n', '\n'))
print('code', os.waitstatus_to_exitcode(s))
