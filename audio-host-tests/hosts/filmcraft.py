"""FilmCraft through `filmcraft-cli`, each job with its own data folder."""
import json
from .common import HostError, call

TICKS = 254_016_000_000  # a second

class Host:
    name = "filmcraft"

    def __init__(self, cli):
        self.cli = cli

    def _run(self, job, steps, label):
        script = job.work / f"{label}.jsonl"
        script.write_text("".join(json.dumps({"id": i, "params": p}) + "\n" for i, p in steps), encoding="utf-8")
        code, out, err = call([self.cli, "run", script, "--data-dir", job.work / "data"], job.env)
        results = [json.loads(line) for line in out.splitlines() if line.startswith("{")]
        bad = [r for r in results if not r["ok"]]
        if code or bad:
            raise HostError(f"{label}: {bad[0]['id']}: {bad[0]['error']}" if bad else f"{label}: {err[-300:]}")
        return results

    def _scan(self, job, plugins):
        folders = [{"format": job.format, "path": str(plugins)}]
        code, out, err = call([self.cli, "exec", "plugins.scan", "folders=" + json.dumps(folders), "--data-dir", job.work / "data", "--compact"], job.env)
        if code:
            raise HostError("scan: " + err[-300:])
        return json.loads(out)["plugins"]

    def render(self, job):
        found = self._scan(job, job.plugins)
        effect = next((p["effect"] for p in found if p["name"] == f"AHT delay {job.delay}"), None)
        if not effect:
            raise HostError("the scan did not find the probe")
        steps = [("file.newProject", {"name": "t", "force": True}),
                 ("file.newSequence", {"name": "s", "sampleRate": job.rate, "video": 1, "audio": 1, "fps": 30}),
                 ("file.import", {"paths": [str(job.source)]})]
        first = self._run(job, steps + [("project.inspect", {})], "look")
        item = next(r for r in first if r["id"] == "file.import")["result"]["items"][0]
        steps += [("timeline.place", {"item": item, "time": 0, "audioTrack": "A1"})]
        placed = self._run(job, steps, "place")
        clip = next(r for r in placed if r["id"] == "timeline.place")["result"]["clips"][0]
        steps += [("effects.apply", {"clips": [clip], "effect": effect})]
        applied = self._run(job, steps + [("sequence.inspect", {})], "apply")
        items = applied[-1]["result"]["audio"][0]["items"]
        index = next(i for i, e in enumerate(items[0]["effects"]) if e["effect"].startswith("plugin"))
        key = {"clip": clip, "effect": index, "param": "0"}
        if job.gain is not None:
            steps += [("effects.setParam", {**key, "value": job.gain})]
        if job.change:
            at, value = job.change
            later = int(at * TICKS)
            steps += [("effects.addKeyframe", {**key, "time": 0, "interp": "hold"}),
                      ("effects.addKeyframe", {**key, "time": later, "interp": "hold"}),
                      ("effects.setKeyframe", {**key, "mediaTime": later, "value": value})]
        out = job.work / "out.wav"
        export = ("file.exportMedia", {"path": str(out), "format": "wav"})
        project = job.work / "project.fcp"
        if job.reopen or job.missing:
            self._run(job, steps + [("file.saveAs", {"path": str(project)})], "save")
            steps = [("file.open", {"path": str(project)})]
        if job.missing:
            empty = job.work / "empty"
            empty.mkdir(exist_ok=True)
            self._scan(job, empty)
            results = self._run(job, steps + [export, ("file.save", {})], "without")
            job.without = out.replace(job.work / "without.wav")
            job.without_warnings = results[-2]["result"].get("result", {}).get("warnings") or []
            self._scan(job, job.plugins)
        results = self._run(job, steps + [export], "export")
        done = results[-1]["result"]
        return out, (done.get("warnings") or []) + (done.get("result", {}).get("warnings") or [])
