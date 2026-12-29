"""The test signal and WAV files (stereo)."""
import array, random, struct

def signal(rate, seconds):
    """Noise with no silent sample, so a shift of even one sample, or a swapped channel, shows."""
    r = random.Random(1)
    return array.array("f", (r.choice((-1, 1)) * r.uniform(0.05, 0.5) for _ in range(2 * int(rate * seconds))))

def write(path, samples, rate):
    data = samples.tobytes()
    header = struct.pack("<4sI4s4sIHHIIHH4sI", b"RIFF", 36 + len(data), b"WAVE", b"fmt ", 16, 3, 2, rate, rate * 8, 8, 32, b"data", len(data))
    path.write_bytes(header + data)

def read(path):
    """Interleaved samples as floats, and the size of one step of the file's format."""
    b = path.read_bytes()
    at, bits, data = 12, 0, b""
    while at + 8 <= len(b):
        name, size = b[at:at + 4], struct.unpack_from("<I", b, at + 4)[0]
        if name == b"fmt ":
            bits = struct.unpack_from("<H", b, at + 22)[0]
        elif name == b"data":
            data = b[at + 8:at + 8 + size]
        at += 8 + size + size % 2
    if bits == 32:
        return array.array("f", data), 1e-6
    if bits == 16:
        return array.array("f", (x / 32768 for x in array.array("h", data))), 2 / 32768
    if bits == 24:
        return array.array("f", (int.from_bytes(data[i:i + 3], "little", signed=True) / 8388608 for i in range(0, len(data), 3))), 4 / 8388608
    raise ValueError(f"{path}: {bits}-bit audio")
