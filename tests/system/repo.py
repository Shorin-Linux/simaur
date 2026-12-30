# repo.py make <dir> <name> <version> <megabytes> [install script] [line of .PKGINFO…]: a package, and a repository of it. repo.py serve <dir> <port>: with as many bytes in a second as /tmp/rate has.
import sys, os, subprocess, time, shutil, http.server
if os.environ.get('SIMAUR_BOX') != '1': sys.exit('Only for a disposable system. SIMAUR_BOX=1 says that this is one.')
if sys.argv[1] == 'make':
    d, name, ver, mb, script, *info = sys.argv[2:] + ([''] if len(sys.argv) == 6 else []); w = '/tmp/mk-' + name; shutil.rmtree(w, ignore_errors=True); os.makedirs(f'{w}/usr/share/{name}'); os.makedirs(d, exist_ok=True)
    open(f'{w}/usr/share/{name}/x', 'wb').write(os.urandom(int(mb) << 20) or b'x'); top = ['.PKGINFO', 'usr']
    if script: open(w + '/.INSTALL', 'w').write(script + '\n'); top.insert(1, '.INSTALL')
    open(w + '/.PKGINFO', 'w').write('\n'.join([f'pkgname = {name}', f'pkgbase = {name}', 'xdata = pkgtype=pkg', f'pkgver = {ver}', 'pkgdesc = Test', 'url = https://example.org', f'builddate = {int(time.time())}', 'packager = Test', f'size = {(int(mb) << 20) + 1}', 'arch = any', 'license = MIT', *info]) + '\n')
    subprocess.run(['bsdtar', '-czf', '.MTREE', '--format=mtree', '--options=!all,use-set,type,uid,gid,mode,time,size,md5,sha256,link', *top], cwd=w, check=True)
    o = f'{d}/{name}-{ver}-any.pkg.tar.zst'; subprocess.run(['bsdtar', '--uid', '0', '--gid', '0', '--zstd', '-cf', o, '.MTREE', *top], cwd=w, check=True); shutil.rmtree(w)
    subprocess.run(['repo-add', '-q', '-R', f'{d}/own.db.tar.gz', o], check=True, stdout=subprocess.DEVNULL)
    if '[own]' not in open('/etc/pacman.conf').read(): s = open('/etc/pacman.conf').read(); open('/etc/pacman.conf', 'w').write(s.replace('[core]', '[own]\nSigLevel = Never\nServer = http://127.0.0.1:8089\n\n[core]', 1))
    shutil.copy(f'{d}/own.db.tar.gz', '/var/lib/pacman/sync/own.db')
else:
    class H(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *a): pass
        def send_head(self):
            # Goes on where it was left, as mirrors do.
            r = self.headers.get('Range'); f = self.translate_path(self.path)
            if not r or not os.path.isfile(f): return super().send_head()
            n = int(r[6:].split('-')[0]); a = open(f, 'rb'); a.seek(n); size = os.path.getsize(f); self.send_response(206); self.send_header('Content-Range', f'bytes {n}-{size - 1}/{size}'); self.send_header('Content-Length', str(size - n)); self.end_headers(); return a
        def copyfile(self, a, b):
            while (x := a.read(1 << 15)):
                b.write(x)
                try: time.sleep(len(x) / float(open('/tmp/rate').read()))
                except (OSError, ValueError): pass
                if os.path.exists('/tmp/net-off'): self.connection.shutdown(2); return
    os.chdir(sys.argv[2]); http.server.ThreadingHTTPServer(('127.0.0.1', int(sys.argv[3])), H).serve_forever()
