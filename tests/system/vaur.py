# vaur.py: a VAUR that's broken in some way, at 127.0.0.2, by what's in /tmp/vaur-mode, and a DNS server at 127.0.0.1 that says no to every name, or nothing while /tmp/dns-silent is there. For a root without a network.
import socket, ssl, threading, time, json, os, urllib.parse, subprocess
R = '/srv/aur'
def mode():
    try: return open('/tmp/vaur-mode').read().strip()
    except OSError: return 'ok'
good = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); good.load_cert_chain(R + '/cert.pem', R + '/key.pem')
if not os.path.exists(R + '/bad.pem'): subprocess.run(f'openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 30 -keyout {R}/badkey.pem -out {R}/bad.pem -subj /CN=vaur.butterfly.so -addext subjectAltName=DNS:vaur.butterfly.so', shell=True, check=True, stderr=subprocess.DEVNULL)
wrong = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); wrong.load_cert_chain(R + '/bad.pem', R + '/badkey.pem')
def send(c, code, b, cut=None, slow=0):
    c.sendall(f'HTTP/1.1 {code} X\r\nContent-Length: {len(b)}\r\nConnection: close\r\n\r\n'.encode())
    if slow:
        for x in b: c.sendall(bytes([x])); time.sleep(slow)
    else: c.sendall(b[:cut])
def one(s):
    try:
        m = mode()
        if m == 'tls': time.sleep(600); return
        c = (wrong if m == 'cert' else good).wrap_socket(s, server_side=True); f = c.makefile('rb'); line = f.readline().decode(); 
        while f.readline().strip(): pass
        p = urllib.parse.unquote(urllib.parse.urlsplit(line.split(' ')[1]).path); open('/tmp/vaur.log', 'a').write(m + ' ' + line)
        if p.startswith('/api/packages/'):
            all = json.load(open(R + '/db.json'))['vaur']; v = all.get(p[14:])
            if v is None: send(c, 404, b'{"error":"Package not found"}'); return
            if m == 'nocommit': v = {k: x for k, x in v.items() if k != 'Commit'}
            if m == 'gcommit': v = v | {'Commit': 'ab' * 20}
            if m == 'gbase': v = v | {'Commit': all['v-other']['Commit']}
            if m == 'ginvalid': v = v | {'Commit': v.get('Bad')}
            b = json.dumps(v).encode()
            if m == '500': send(c, 500, b'oh no')
            elif m == 'html': send(c, 200, b'<html>Sorry, we will be back soon</html>')
            elif m == 'cut': send(c, 200, b[:len(b) // 2])
            elif m == 'short': send(c, 200, b, cut=len(b) // 2)
            elif m == 'hang': time.sleep(600)
            elif m == 'trickle': send(c, 200, b, slow=.5)
            else: send(c, 200, b)
            return
        n = p.split('/')[1]; q = p
        if m == 'gbase': q = p.replace(n, 'v-other.git', 1)
        if m == 'ginvalid': q = p.replace(n, 'v-invalid-' + n, 1)
        f = os.path.realpath(R + '/vaur' + q); b = open(f, 'rb').read() if f.startswith(R + '/vaur/') and os.path.isfile(f) else None
        if m == 'gdrop': return
        if m == 'ghang': time.sleep(600)
        if m == 'g500': send(c, 500, b'oh no')
        elif m == 'g404' or b is None: send(c, 404, b'')
        elif m == 'gtrickle': send(c, 200, b, slow=.3)
        else: send(c, 200, b)
    except (OSError, ssl.SSLError): pass
    finally: s.close()
def dns():
    u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); u.bind(('127.0.0.1', 53))
    while True:
        b, a = u.recvfrom(4096)
        if not (os.path.exists('/tmp/dns-silent') and b'butterfly' in b): u.sendto(b[:2] + b'\x81\x83' + b[4:6] + b'\0\0\0\0\0\0' + b[12:], a)
threading.Thread(target=dns, daemon=True).start()
l = socket.create_server(('127.0.0.2', 443), backlog=64)
while True: s, _ = l.accept(); threading.Thread(target=one, args=(s,), daemon=True).start()
