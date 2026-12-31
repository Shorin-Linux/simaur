# aur.py: an AUR, Arch's copy of it on GitHub and a VAUR of our own for the disposable root, by their real names (GitHub's only once /etc/hosts says so). As root there: aur.py setup <recipes.py> makes the repositories in /srv/aur and has the system trust them; aur.py serve serves them.
# While /tmp/net-off is there nobody gets an answer, while /tmp/aur-off is there only VAUR gives one, while /tmp/aur-hangs is there the AUR takes connections and says nothing, which goes for its repositories alone with /tmp/git-hangs, and while /tmp/net-slow is there each takes as many seconds.
import os, sys, json, ssl, subprocess, http.server, urllib.parse, time, shutil, re
if os.environ.get('SIMAUR_BOX') != '1': sys.exit('Only for a disposable system. SIMAUR_BOX=1 says that this is one.')
R = '/srv/aur'; COPY = R + '/copy/archlinux/aur.git'
def sh(c, **k): return subprocess.run(c, shell=isinstance(c, str), check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, **k)
GIT = {'GIT_AUTHOR_NAME': 'x', 'GIT_AUTHOR_EMAIL': 'x@example.org', 'GIT_COMMITTER_NAME': 'x', 'GIT_COMMITTER_EMAIL': 'x@example.org', 'HOME': '/tmp', 'PATH': '/usr/bin', 'GIT_CONFIG_GLOBAL': '/dev/null'}
def commit(d, files, bare):
    os.makedirs(d, exist_ok=True)
    if not os.path.exists(d + '/.git'): sh(['git', 'init', '-q', '-b', 'master', d], env=GIT)
    for n, t in files.items():
        p = os.path.join(d, n); os.makedirs(os.path.dirname(p), exist_ok=True); open(p, 'wb').write(t if isinstance(t, bytes) else t.encode())
    sh(['git', '-C', d, 'add', '-A', '-f'], env=GIT); sh(['git', '-C', d, 'commit', '-q', '--allow-empty', '-m', 'x'], env=GIT)
    shutil.rmtree(bare, ignore_errors=True); sh(['git', 'clone', '-q', '--bare', d, bare], env=GIT); sh(['git', '-C', bare, 'update-server-info'], env=GIT)
    sh(['git', '-C', bare, 'config', 'uploadpack.allowFilter', 'true'], env=GIT)
    return subprocess.run(['git', '-C', d, 'rev-parse', 'HEAD'], env=GIT, capture_output=True, text=True).stdout.strip()
def put(base, files, srcinfo=None):
    w = f'{R}/work/{base}'; os.makedirs(w, exist_ok=True)
    if srcinfo is None:
        t = '/tmp/mk'; shutil.rmtree(t, ignore_errors=True); os.makedirs(t); os.chmod(t, 0o777)
        for n, c in files.items(): open(f'{t}/{n}', 'wb').write(c if isinstance(c, bytes) else c.encode())
        srcinfo = subprocess.run(['setpriv', '--reuid', '65534', '--regid', '65534', '--clear-groups', 'makepkg', '--printsrcinfo'], cwd=t, capture_output=True, text=True, env={'PATH': '/usr/bin', 'HOME': '/tmp', 'SRCDEST': '/tmp', 'BUILDDIR': '/tmp'})
        if srcinfo.returncode: print(base, srcinfo.stderr)
        srcinfo = srcinfo.stdout
    c = commit(w, files | {'.SRCINFO': srcinfo}, f'{R}/git/{base}.git')
    if not os.path.exists(COPY): sh(['git', 'init', '-q', '--bare', COPY], env=GIT); sh(['git', '-C', COPY, 'config', 'uploadpack.allowFilter', 'true'], env=GIT)
    sh(['git', '-C', COPY, 'fetch', '-q', '--no-tags', w, f'+HEAD:refs/heads/{base}'], env=GIT)
    info, cur, whole = [], None, {}
    for l in srcinfo.splitlines():
        if ' = ' not in l: continue
        k, v = l.strip().split(' = ', 1)
        if k == 'pkgbase': cur = whole
        elif k == 'pkgname': cur = {'pkgname': [v]}; info.append(cur)
        if cur is not None and k != 'pkgname': cur.setdefault(k, []).append(v)
    ver = (whole.get('epoch', [''])[0] + ':' if 'epoch' in whole else '') + whole.get('pkgver', ['1'])[0] + '-' + whole.get('pkgrel', ['1'])[0]
    return c, [{'Name': p['pkgname'][0], 'PackageBase': base, 'Version': ver, 'NumVotes': 1, 'LastModified': int(time.time()), 'Provides': p.get('provides', whole.get('provides', []))} for p in info]
def setup(f):
    os.makedirs(R + '/git', exist_ok=True); os.makedirs(R + '/vaur', exist_ok=True)
    env = {'sh': sh, 'GIT': GIT, 'COPY': COPY, 'put': put, 'commit': commit, 'R': R, 'info': {}, 'vaur': {}}
    if os.path.exists(R + '/db.json'): d = json.load(open(R + '/db.json')); env['info'], env['vaur'] = d['info'], d['vaur']
    def add(base, files, srcinfo=None, votes=1, status=None, gone=False, **more):
        if isinstance(files, str): files = {'PKGBUILD': files}
        c, v = put(base, files, srcinfo)
        for p in v:
            p['NumVotes'] = votes; env['info'][p['Name']] = p | more
            if status: env['vaur'][p['Name']] = p | {'Status': status, 'Commit': c, 'Score': 9 if status == 'unsafe' else 1, 'Findings': ['It sends \x1b[31mthings\x1b[0m away.', 'And more.']}
        if status == 'safe': shutil.rmtree(f'{R}/vaur/{base}.git', ignore_errors=True); shutil.copytree(f'{R}/git/{base}.git', f'{R}/vaur/{base}.git')
        if gone: shutil.rmtree(f'{R}/git/{base}.git')
    env['add'] = add
    exec(open(f).read(), env)
    json.dump({'info': env['info'], 'vaur': env['vaur']}, open(R + '/db.json', 'w'))
    names = 'aur.archlinux.org vaur.butterfly.so code.example.org aur2.example.org'
    if names not in open('/etc/hosts').read(): open('/etc/hosts', 'a').write(f'\n127.0.0.1 {names}\n::1 {names}\n')
    if not os.path.exists(R + '/cert.pem'):
        sh(f"openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 30 -keyout {R}/key.pem -out {R}/cert.pem -subj /CN=test -addext 'subjectAltName={','.join('DNS:' + n for n in names.split() + ['github.com'])}' -addext basicConstraints=critical,CA:TRUE")
        sh(f'trust anchor --store {R}/cert.pem')
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.0'
    def log_message(self, *a): open('/tmp/aur.log', 'a').write(self.headers.get('Host', '') + ' ' + self.requestline + ' ' + self.headers.get('User-Agent', '') + '\n')
    def say(self, code, b, kind='application/json'):
        self.send_response(code); self.send_header('Content-Type', kind); self.send_header('Content-Length', str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_POST(self): self.do_GET()
    def do_GET(self):
        if os.path.exists('/tmp/net-off'): self.connection.close(); return
        if os.path.exists('/tmp/net-slow'): time.sleep(float(open('/tmp/net-slow').read()))
        u = urllib.parse.urlsplit(self.path); q = urllib.parse.parse_qs(u.query); p = urllib.parse.unquote(u.path); host = self.headers.get('Host', '').split(':')[0]
        d = json.load(open(R + '/db.json')); info = d['info']
        if os.path.exists('/tmp/aur-bad'): return self.say(int(open('/tmp/aur-bad').read()), b'<html>sorry</html>', 'text/html')
        if host == 'vaur.butterfly.so':
            if os.path.exists('/tmp/vaur-off'): self.connection.close(); return
            if p.startswith('/api/packages/'): n = p[14:]; return self.say(200, json.dumps(d['vaur'][n]).encode()) if n in d['vaur'] else self.say(404, b'{"error":"Package not found"}')
            f = os.path.realpath(R + '/vaur' + p)
            return self.say(200, open(f, 'rb').read(), 'text/plain') if f.startswith(R + '/vaur/') and os.path.isfile(f) else self.say(404, b'')
        if os.path.exists('/tmp/aur-off'): self.connection.close(); return
        if os.path.exists('/tmp/aur-hangs') and host == 'aur.archlinux.org': time.sleep(200); return
        p = p.removeprefix('/sub')
        if p == '/rpc/v5/info': return self.say(200, json.dumps({'version': 5, 'type': 'multiinfo', 'results': [info[n] for n in q.get('arg[]', []) if n in info]}).encode())
        if p.startswith('/rpc/v5/search/'): n = p[15:]; v = [i for i in info.values() if any(re.split('[<>=]', x)[0] == n for x in i.get('Provides', []) + [i['Name']])]; return self.say(200, json.dumps({'version': 5, 'type': 'search', 'results': v}).encode())
        if host == 'aur2.example.org' and not p.startswith('/rpc/'): # Another AUR, with nothing but files.
            f = os.path.realpath(R + '/git' + p.removeprefix('/sub')); return self.say(200, open(f, 'rb').read(), 'text/plain') if '.git/' in p and f.startswith(R + '/git/') and os.path.isfile(f) else self.say(404, b'')
        if host == 'aur.archlinux.org' and '.git/' in p:
            if os.path.exists('/tmp/git-hangs'): time.sleep(200); return
            if os.path.exists('/tmp/git-bad'): # Only these are out of order. 0: nobody answers.
                c, which = open('/tmp/git-bad').read().split()
                if re.fullmatch(which, p[1:].split('.git/')[0]): return self.say(int(c), b'<html>sorry</html>', 'text/html') if int(c) else self.connection.close()
        if host == 'code.example.org' and p.startswith('/hang/'): time.sleep(200); return # It takes the connection and says nothing.
        if host == 'code.example.org' and p.startswith('/files/'):
            f = R + p; return self.say(200, open(f, 'rb').read(), 'application/octet-stream') if '..' not in p and os.path.isfile(f) else self.say(404, b'')
        if '.git/' in p:
            n = int(self.headers.get('Content-Length') or 0); body = self.rfile.read(n) if n else b''
            if not n and self.command == 'POST':
                while (s := int(self.rfile.readline(), 16)): body += self.rfile.read(s); self.rfile.readline()
            e = {'GIT_PROJECT_ROOT': R + {'code.example.org': '/code', 'github.com': '/copy'}.get(host, '/git'), 'GIT_HTTP_EXPORT_ALL': '1', 'PATH_INFO': p, 'QUERY_STRING': u.query, 'REQUEST_METHOD': self.command, 'CONTENT_TYPE': self.headers.get('Content-Type', ''), 'CONTENT_LENGTH': str(len(body)), 'PATH': '/usr/bin', 'HOME': '/tmp', 'GIT_CONFIG_COUNT': '1', 'GIT_CONFIG_KEY_0': 'safe.directory', 'GIT_CONFIG_VALUE_0': '*', 'REMOTE_ADDR': '127.0.0.1'}
            for h in ('Content-Encoding', 'Git-Protocol'):
                if self.headers.get(h): e['HTTP_' + h.upper().replace('-', '_')] = self.headers[h]
            o = subprocess.run(['/usr/lib/git-core/git-http-backend'], input=body, capture_output=True, env=e).stdout; head, _, b = o.partition(b'\r\n\r\n'); code = 200
            hs = [l.split(': ', 1) for l in head.decode().split('\r\n') if ': ' in l]
            for k, v in hs:
                if k == 'Status': code = int(v.split()[0])
            self.send_response(code); [self.send_header(k, v) for k, v in hs if k != 'Status']; self.send_header('Content-Length', str(len(b))); self.end_headers(); return self.wfile.write(b)
        self.say(404, b'')
if sys.argv[1] == 'setup': setup(sys.argv[2])
else:
    import socket
    class S(http.server.ThreadingHTTPServer): address_family = socket.AF_INET6
    s = S((os.environ.get('AUR_AT', '::'), 443), H); c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(R + '/cert.pem', R + '/key.pem'); s.socket = c.wrap_socket(s.socket, server_side=True); s.serve_forever()
