"""Builds the probe and lays it out as a CLAP file and a VST3 bundle under build/plugins."""
import platform, shutil, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
TARGET = ROOT / "build" / "target"
subprocess.run(["cargo", "build", "--release", "--target-dir", str(TARGET)], cwd=ROOT / "plugin", check=True)
system = platform.system()
if system == "Windows":
    library, inside = "audio_host_tests_probe.dll", "x86_64-win/probe.vst3"
elif system == "Linux":
    library, inside = "libaudio_host_tests_probe.so", f"{platform.machine()}-linux/probe.so"
else:
    sys.exit("only Windows and Linux bundles are laid out so far")
for target in (ROOT / "build/plugins/clap/probe.clap", ROOT / "build/plugins/vst3/probe.vst3/Contents" / inside):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(TARGET / "release" / library, target)
    print(target)
