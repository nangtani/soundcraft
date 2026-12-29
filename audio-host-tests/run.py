"""Runs the rules in each host, then again with the probe broken on purpose.

    python build.py
    python run.py --filmcraft C:\\path\\to\\filmcraft-cli.exe --soundcraft C:\\path\\to\\soundcraft-cli.exe

A rule passes a host when the audio it exported is what the probe's arithmetic says. Each rule names
a fault it must catch: with the probe broken that way the same rule has to fail, or its pass is worth
nothing. Exit code 0: every rule passed and every fault was caught.
"""
import argparse, json, os, shutil, sys, tempfile, traceback
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path

import audio
from hosts import filmcraft, soundcraft
from hosts.common import HostError

ROOT = Path(__file__).resolve().parent
SECONDS = 4

@dataclass
class Rule:
    name: str
    checks: str
    delay: int = 0
    rate: int = 48000
    gain: float | None = None
    change: tuple | None = None  # (seconds, gain)
    reopen: bool = False
    missing: bool = False
    fault: str | None = None

RULES = [
    Rule("plain", "audio arrives and leaves unchanged, left and right in place", fault="swap"),
    Rule("exact", "nothing quietly changes the level", fault="lossy"),
    *[Rule(f"delay-{d}", f"a delay of {d} samples is corrected to the sample", delay=d, fault="late") for d in (64, 4096, 48000, 456000)],
    Rule("past-limit", "a delay too long to correct is bypassed with a warning, never played out of time", delay=1440000, fault="unreported"),
    Rule("end", "the last of a delayed clip is not lost", delay=48000, fault="cut-tail"),
    Rule("rate-44100", "delay is right at 44.1 kHz", delay=4096, rate=44100, fault="late"),
    Rule("rate-96000", "delay is right at 96 kHz", delay=4096, rate=96000, fault="late"),
    Rule("setting", "a setting arrives exactly, from the first sample", gain=0.25, fault="deaf"),
    Rule("change", "a setting changed during the clip changes there", change=(2, 0.25), fault="deaf"),
    Rule("change-delayed", "the same, behind a long delay", delay=48000, change=(2, 0.25), fault="deaf"),
    Rule("reopen", "a setting survives save and reopen", delay=64, gain=0.25, reopen=True, fault="deaf"),
    Rule("missing", "without the plug-in audio passes through, and the setting is kept", delay=64, gain=0.25, missing=True, fault="deaf"),
    Rule("calls", "sample rate, block size and call order are what the plug-in was told", fault="wrong-rate"),
]

@dataclass
class Job:
    rule: Rule
    host: object
    format: str
    fault: str | None
    work: Path
    source: Path
    plugins: Path
    env: dict = field(default_factory=dict)
    without: Path | None = None
    without_warnings: list = field(default_factory=list)

    def __getattr__(self, name):  # the rule's settings
        return getattr(self.__dict__["rule"], name)

def differs(out, want, step, frames):
    """None when the first `frames` frames match, else where they first don't."""
    if len(out) < 2 * frames:
        return f"only {len(out) // 2} of {frames} frames"
    for i in range(2 * frames):
        if abs(out[i] - want[i]) > step:
            return f"differs from {i // 2} samples in ({out[i]:.4f}, expected {want[i]:.4f})"
    return None

def read_log(path):
    calls = []
    for line in path.read_text(encoding="utf-8").splitlines() if path.exists() else []:
        who, fmt, delay, what, *more = line.split(" ")
        calls.append((who, what, dict(m.split("=", 1) for m in more if "=" in m)))
    return calls

def edges(log):
    """Silent samples each instance was fed before the first sound and after the last."""
    heard = {}
    for who, what, more in log:
        if what == "process":
            heard.setdefault(who, []).append((int(more["frames"]), int(more["first"]), int(more["last"])))
    leads, tails = [], []
    for calls in heard.values():
        total = sum(c[0] for c in calls)
        at, first, last = 0, None, None
        for frames, a, z in calls:
            if a >= 0:
                first = at + a if first is None else first
                last = at + z
            at += frames
        if first is not None:
            leads.append(first)
            tails.append(total - 1 - last)
    return (max(leads), max(tails)) if leads else (None, None)

def judge(job, out_path, warnings, log):
    source = audio.read(job.source)[0]
    out, step = audio.read(out_path)
    frames = len(source) // 2
    rule = job.rule
    gain = 1.0 if rule.gain is None else rule.gain
    scaled = lambda g: [x * g for x in source]
    if rule.name == "calls":
        activations = [m for _, what, m in log if what == "activate"]
        processed = [m for _, what, m in log if what == "process"]
        if not processed:
            return False, "the probe was never run"
        wrong = sorted({float(m["rate"]) for m in activations if float(m["rate"]) != rule.rate})
        if wrong:
            return False, f"told a sample rate of {wrong[0]:g}"
        bad = sum(m["ok"] != "1" for m in processed)
        sizes = sorted({int(m["frames"]) for m in processed})
        return bad == 0, f"{bad} bad calls" if bad else f"blocks of {sizes[0]} to {sizes[-1]}"
    if rule.name == "past-limit":
        if not any(out):
            return False, "the export is silent" + ("" if warnings else ", with no warning")
        problem = differs(out, source, step, frames)
        if problem:
            return False, problem
        return bool(warnings), "bypassed, with a warning" if warnings else "bypassed with no warning"
    if rule.change:
        at, value = rule.change
        boundary = int(at * rule.rate)
        ratio = [out[2 * i] / source[2 * i] for i in range(frames)]
        changed = next((i for i in range(frames) if abs(ratio[i] - 1) > 0.02), None)
        if changed is None:
            return False, "the setting never changed"
        offset = changed - boundary
        want = source[:2 * changed] + type(source)("f", (x * value for x in source[2 * changed:]))
        near = 2 * 1024
        for i in range(len(want)):
            if abs(i - 2 * changed) > near and abs(out[i] - want[i]) > step:
                return False, f"wrong {i // 2} samples in, change seen at {offset:+} samples"
        return abs(offset) <= 1024, f"changes {offset:+} samples from the keyframe"
    if rule.missing:
        without, without_step = audio.read(job.without)
        problem = differs(without, source, without_step, frames)
        if problem:
            return False, "without the plug-in: " + problem
    problem = differs(out, scaled(gain), step, frames)
    note = ""
    if not problem and rule.delay:
        lead, tail = edges(log)
        note = f"fed {lead} silent samples first, {tail} after"
    return problem is None, problem or note

def run(job):
    job.work.mkdir(parents=True, exist_ok=True)
    log = job.work / "probe.log"
    job.env = {**os.environ, "AUDIO_HOST_TESTS_LOG": str(log), "AUDIO_HOST_TESTS_FAULT": job.fault or ""}
    try:
        out, warnings = job.host.render(job)
        ok, note = judge(job, out, warnings, read_log(log))
        error = False
    except HostError as e:
        ok, note, error = False, str(e), True
    except Exception:
        ok, note, error = False, traceback.format_exc(limit=3), True
    return {"host": job.host.name, "format": job.format, "rule": job.rule.name, "fault": job.fault, "ok": ok, "error": error, "note": note}

def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--filmcraft")
    p.add_argument("--soundcraft")
    p.add_argument("--format", choices=["clap", "vst3"], action="append")
    p.add_argument("--rule", action="append")
    p.add_argument("--no-faults", action="store_true")
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--out", type=Path)
    a = p.parse_args()
    hosts = [m.Host(str(Path(cli).resolve())) for m, cli in ((filmcraft, a.filmcraft), (soundcraft, a.soundcraft)) if cli]
    if not hosts:
        p.error("name at least one host")
    if not (ROOT / "build/plugins/clap/probe.clap").exists():
        p.error("run build.py first")
    work = (a.out or Path(tempfile.mkdtemp(prefix="audio-host-tests-"))).resolve()
    work.mkdir(parents=True, exist_ok=True)
    rules = [r for r in RULES if not a.rule or r.name in a.rule]
    for rate in {r.rate for r in rules}:
        audio.write(work / f"in{rate}.wav", audio.signal(rate, SECONDS), rate)
    jobs = []
    for host in hosts:
        for fmt in a.format or ["clap", "vst3"]:
            for rule in rules:
                for fault in [None] if a.no_faults or not rule.fault else [None, rule.fault]:
                    place = work / host.name / fmt / (rule.name + (f"-{fault}" if fault else ""))
                    shutil.rmtree(place, ignore_errors=True)
                    jobs.append(Job(rule, host, fmt, fault, place, work / f"in{rule.rate}.wav", ROOT / "build/plugins" / fmt))
    with ThreadPoolExecutor(a.jobs) as pool:
        results = list(pool.map(run, jobs))
    (work / "results.json").write_text(json.dumps(results, indent=1), encoding="utf-8")
    failed = 0
    for r in results:
        if r["fault"]:
            continue
        control = next((c for c in results if c["fault"] and (c["host"], c["format"], c["rule"]) == (r["host"], r["format"], r["rule"])), None)
        # a fault only counts as caught when the host ran and the rule said no
        caught = "" if not control else "caught" if not control["ok"] and not control["error"] else "NOT CAUGHT"
        if not r["ok"]:
            caught = ""
        verdict = "pass" if r["ok"] else "ERROR" if r["error"] else "FAIL"
        failed += verdict != "pass" or caught == "NOT CAUGHT"
        print(f"{r['host']:10} {r['format']:4} {r['rule']:15} {verdict:5} {caught:10} {r['note']}")
    print(f"\n{work}")
    sys.exit(1 if failed else 0)

if __name__ == "__main__":
    main()
