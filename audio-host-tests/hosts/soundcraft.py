"""SoundCraft through `soundcraft-cli`, each job with its own settings folder."""
import json
from .common import HostError, call

class Host:
    name = "soundcraft"

    def __init__(self, cli):
        self.cli = cli

    def _env(self, job, plugins):
        return {**job.env, "CLAP_PATH": str(plugins), "VST3_PATH": str(plugins),
                "SOUNDCRAFT_CONFIG_DIR": str(job.work / "config"), "SOUNDCRAFT_NO_SYSTEM_PLUGINS": "1", "SOUNDCRAFT_NO_PREFS": "1"}

    def _run(self, job, commands, plugins, extra=()):
        args = [self.cli, "run", *extra]
        for name, params in commands:
            args += ["--cmd", f"{name}={json.dumps(params)}"]
        code, out, err = call(args, self._env(job, plugins))
        said = (out + err).strip()
        if code:
            raise HostError(said[-400:])
        return said

    def render(self, job):
        code, out, err = call([self.cli, "run", "--cmd", f"engine.{job.format}_plugins={{}}"], self._env(job, job.plugins))
        listed = json.loads(out[out.index("["):out.rindex("]") + 1]) if "[" in out else []
        plugin = next((p["id"] for p in listed if p["name"] == f"AHT delay {job.delay}"), None)
        if not plugin:
            raise HostError("the scan did not find the probe: " + (out + err)[-300:])
        commands = [("session.new", {"name": "t", "sample_rate": job.rate})] if job.rate != 48000 else []
        commands += [("file.import_audio", {"path": str(job.source), "at": 0, "new_tracks": True}),
                     ("mix.insert", {"track": 2, "plugin": plugin})]
        if job.gain is not None:
            commands += [("mix.insert_params", {"track": 2, "slot": 0, "params": {"Gain": job.gain}})]
        if job.change:
            at, value = job.change
            sample = int(at * job.rate)
            for when, v in ((0, 1.0), (sample - 1, 1.0), (sample, value)):
                commands += [("automation.set_point", {"track": 2, "param": "plugin:a:Gain", "at": when, "value": v})]
        out = job.work / "out.wav"
        bounce = ("file.bounce_mix", {"path": str(out), "bit_depth": "32f", "dither": False})
        warnings = []
        if not (job.reopen or job.missing):
            said = self._run(job, commands + [bounce], job.plugins)
        else:
            project = job.work / "session.scraft"
            self._run(job, commands, job.plugins, ["--save", project])
            if job.missing:
                empty = job.work / "empty"
                empty.mkdir(exist_ok=True)
                said = self._run(job, [bounce], empty, ["--in", project, "--save", job.work / "resaved.scraft"])
                job.without = out.replace(job.work / "without.wav")
                job.without_warnings = [said]
                project = job.work / "resaved.scraft"
            said = self._run(job, [bounce], job.plugins, ["--in", project])
        warnings += [line for line in said.splitlines() if "warn" in line.lower() or "latency" in line.lower() or "bypass" in line.lower()]
        return out, warnings
