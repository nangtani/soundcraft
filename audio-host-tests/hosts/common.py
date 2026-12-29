import subprocess

class HostError(Exception):
    pass

def call(args, env, timeout=180):
    try:
        r = subprocess.run([str(a) for a in args], env=env, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout)
    except subprocess.TimeoutExpired:
        raise HostError("the host did not finish")
    return r.returncode, r.stdout, r.stderr
