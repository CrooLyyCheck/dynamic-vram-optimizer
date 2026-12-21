# Invoked by pkexec /usr/bin/python3 -I -S -c. The packaged binary is data on
# stdin. Never resolve a path into the caller's home or a user-mounted image.
import fcntl, hashlib, os, stat, subprocess, sys, tempfile
if os.geteuid() != 0:
    raise PermissionError()
os.chdir('/')
os.umask(0o022)
binary = sys.stdin.buffer.read(8388609)
if len(binary) > 8388608 or hashlib.sha256(binary).hexdigest() != '@SHA256@':
    raise ValueError('helper digest')
files = {
    '/usr/local/libexec/dvo-service-helper': (binary, 0o755),
    '/etc/systemd/system/dvo-service.socket': (r"""@SOCKET@""".encode(), 0o644),
    '/etc/systemd/system/dvo-service@.service': (r"""@SERVICE@""".encode(), 0o644),
    '/usr/share/polkit-1/actions/io.dynamic-vram.optimizer.policy': (r"""@POLICY@""".encode(), 0o644),
}

def directory(path, mode=0o755):
    parent = '/'
    for part in path.strip('/').split('/'):
        parent = os.path.join(parent, part)
        try:
            os.mkdir(parent, mode if parent == path else 0o755)
        except FileExistsError:
            pass
        s = os.lstat(parent)
        if not stat.S_ISDIR(s.st_mode) or s.st_uid or (s.st_mode & 0o022):
            raise PermissionError(parent)

directory('/var/lib/dvo-service', 0o700)
lock = os.open('/var/lib/dvo-service', os.O_DIRECTORY | os.O_RDONLY)
fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
for path, (data, mode) in files.items():
    directory(os.path.dirname(path))
    if os.path.lexists(path):
        s = os.lstat(path)
        if not stat.S_ISREG(s.st_mode) or s.st_uid or stat.S_IMODE(s.st_mode) != mode or open(path, 'rb').read() != data:
            raise FileExistsError(path)
for path, (data, mode) in files.items():
    if os.path.lexists(path):
        continue
    with tempfile.NamedTemporaryFile(dir=os.path.dirname(path)) as tmp:
        tmp.write(data)
        tmp.flush()
        os.fchmod(tmp.fileno(), mode)
        os.fsync(tmp.fileno())
        os.link(tmp.name, path)
for args in (['daemon-reload'], ['enable', '--now', 'dvo-service.socket']):
    subprocess.run(['/usr/bin/systemctl', '--system', '--no-ask-password', *args], check=True,
                   stdin=subprocess.DEVNULL, env={'PATH':'/usr/bin:/bin'}, timeout=30)
