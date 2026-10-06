import os
import sys
import wave
import zlib
import numpy as np

SR = 48000
ROOT = os.path.join(os.path.dirname(__file__), "..", "apps", "desktop", "resources", "sounds")


def timeline(n):
    return np.arange(n) / SR


def band(x, lo, hi):
    spectrum = np.fft.rfft(x)
    freqs = np.fft.rfftfreq(len(x), 1 / SR)
    freqs[0] = 1e-6
    mag = 1.0 / (1.0 + (freqs / hi) ** 4) / (1.0 + (lo / freqs) ** 4)
    return np.fft.irfft(spectrum * mag, len(x))


def body(n, f0, f1, tau_ms, delay_ms=0.0, gain=1.0):
    t = timeline(n)
    sweep = f1 + (f0 - f1) * np.exp(-t / 0.012)
    phase = 2 * np.pi * np.cumsum(sweep) / SR
    env = np.exp(-t / (tau_ms / 1000.0))
    x = np.sin(phase) * env * gain
    shift = int(delay_ms * SR / 1000)
    if shift:
        x = np.concatenate([np.zeros(shift), x])[:n]
    return x


def burst(n, rng, lo, hi, tau_ms, delay_ms=0.0, gain=1.0):
    t = timeline(n)
    x = band(rng.standard_normal(n), lo, hi) * np.exp(-t / (tau_ms / 1000.0)) * gain
    shift = int(delay_ms * SR / 1000)
    if shift:
        x = np.concatenate([np.zeros(shift), x])[:n]
    return x


def ping(n, freq, tau_ms, delay_ms=0.0, gain=1.0):
    t = timeline(n)
    x = np.sin(2 * np.pi * freq * t) * np.exp(-t / (tau_ms / 1000.0)) * gain
    shift = int(delay_ms * SR / 1000)
    if shift:
        x = np.concatenate([np.zeros(shift), x])[:n]
    return x


def finish(x, peak):
    n = len(x)
    fade_in = int(0.0003 * SR)
    fade_out = int(0.006 * SR)
    x = x.copy()
    x[:fade_in] *= np.linspace(0, 1, fade_in)
    x[-fade_out:] *= np.linspace(1, 0, fade_out)
    top = np.max(np.abs(x))
    if top > 0:
        x = x / top * peak
    return x


def jitter(rng, value, amount):
    return value * (1 + rng.uniform(-amount, amount))


def key_voice(rng, dur_ms, f0, f1, tau, click, noise_hi, peak, extra=None):
    n = int(dur_ms * SR / 1000)
    f0 = jitter(rng, f0, 0.08)
    f1 = jitter(rng, f1, 0.06)
    x = body(n, f0, f1, jitter(rng, tau, 0.12), gain=1.0)
    x += burst(n, rng, 1500, noise_hi, 1.6, gain=0.55)
    x += ping(n, jitter(rng, click, 0.05), 0.9, gain=0.45)
    if extra:
        x = extra(x, n, rng)
    return finish(x, peak * rng.uniform(0.93, 1.0))


def caps_extra(x, n, rng):
    x += body(n, 210, 150, 22, delay_ms=24, gain=0.55)
    x += burst(n, rng, 2000, 5000, 1.4, delay_ms=24, gain=0.3)
    return x


def enter_extra(x, n, rng):
    x += ping(n, 1900 * rng.uniform(0.96, 1.04), 38, delay_ms=4, gain=0.12)
    x += body(n, 170, 110, 40, delay_ms=36, gain=0.5)
    x += burst(n, rng, 1800, 4500, 1.6, delay_ms=36, gain=0.3)
    return x


def mouse_voice(rng, dur_ms, freq, thump, tau, thump_tau, peak, noise_lo=3000, noise_hi=9000):
    n = int(dur_ms * SR / 1000)
    x = ping(n, jitter(rng, freq, 0.05), tau, gain=0.8)
    x += burst(n, rng, noise_lo, noise_hi, 1.2, gain=0.7)
    x += body(n, jitter(rng, thump, 0.06), jitter(rng, thump * 0.7, 0.06), thump_tau, delay_ms=1.5, gain=0.55)
    x += ping(n, jitter(rng, freq * 0.6, 0.05), tau * 1.6, delay_ms=9, gain=0.35)
    return finish(x, peak * rng.uniform(0.93, 1.0))


def wheel_voice(rng, peak):
    n = int(34 * SR / 1000)
    x = burst(n, rng, 1800, 6500, 2.6, gain=0.9)
    x += ping(n, jitter(rng, 1500, 0.1), 3.2, gain=0.6)
    x += body(n, jitter(rng, 420, 0.1), 300, 6, gain=0.3)
    return finish(x, peak * rng.uniform(0.9, 1.0))


def side_voice(rng, freq, peak):
    n = int(56 * SR / 1000)
    x = ping(n, jitter(rng, freq, 0.06), 9, gain=0.8)
    x += burst(n, rng, 2500, 7000, 1.5, gain=0.5)
    x += body(n, jitter(rng, 300, 0.06), 200, 12, delay_ms=1, gain=0.4)
    return finish(x, peak * rng.uniform(0.92, 1.0))


def space_extra(x, n, rng):
    x += body(n, 130, 85, 30, delay_ms=14, gain=0.45)
    x += burst(n, rng, 1200, 3500, 5.0, delay_ms=8, gain=0.25)
    return x


def backspace_extra(x, n, rng):
    x += ping(n, 1700 * rng.uniform(0.96, 1.04), 6, delay_ms=3, gain=0.1)
    x += body(n, 160, 105, 28, delay_ms=18, gain=0.4)
    return x


def row(f0, f1, tau, click):
    return lambda r: key_voice(r, 100, f0, f1, tau, click, 5200, 0.5)


RECIPES = {
    "Mouse/99_Prototype/prototype_left": lambda r: mouse_voice(r, 64, 2600, 220, 6, 12, 0.55),
    "Mouse/99_Prototype/prototype_right": lambda r: mouse_voice(r, 66, 2000, 180, 7, 13, 0.5, 2500, 8000),
    "Mouse/99_Prototype/prototype_middle": lambda r: mouse_voice(r, 92, 1100, 140, 16, 22, 0.55, 1800, 5500),
    "Mouse/99_Prototype/prototype_wheel": lambda r: wheel_voice(r, 0.36),
    "Mouse/99_Prototype/prototype_side_back": lambda r: side_voice(r, 1300, 0.42),
    "Mouse/99_Prototype/prototype_side_forward": lambda r: side_voice(r, 1750, 0.42),
    "Key/99_Prototype/prototype_alpha_R1": row(250, 165, 21, 3400),
    "Key/99_Prototype/prototype_alpha_R2": row(260, 170, 22, 3200),
    "Key/99_Prototype/prototype_alpha_R3": row(270, 176, 22, 3100),
    "Key/99_Prototype/prototype_alpha_R4": row(285, 185, 20, 3300),
    "Key/99_Prototype/prototype_mod_tab": lambda r: key_voice(r, 130, 190, 120, 32, 2400, 4500, 0.52),
    "Key/99_Prototype/prototype_mod_caps": lambda r: key_voice(r, 170, 150, 95, 40, 2600, 4500, 0.55, caps_extra),
    "Key/99_Prototype/prototype_mod_shift": lambda r: key_voice(r, 90, 210, 140, 18, 2200, 3800, 0.42),
    "Key/99_Prototype/prototype_mod_ctrl": lambda r: key_voice(r, 80, 290, 200, 16, 3600, 5500, 0.44),
    "Key/99_Prototype/prototype_mod_alt": lambda r: key_voice(r, 80, 340, 230, 14, 3900, 5800, 0.44),
    "Key/99_Prototype/prototype_mod_enter": lambda r: key_voice(r, 210, 140, 90, 55, 2800, 4800, 0.6, enter_extra),
    "Key/99_Prototype/prototype_mod_escape": lambda r: key_voice(r, 64, 520, 380, 9, 4200, 6500, 0.4),
    "Key/99_Prototype/prototype_mod_space": lambda r: key_voice(r, 190, 150, 90, 42, 2000, 4200, 0.58, space_extra),
    "Key/99_Prototype/prototype_mod_backspace": lambda r: key_voice(r, 140, 200, 125, 30, 2600, 4600, 0.54, backspace_extra),
}


def write(path, samples):
    data = np.clip(samples, -1, 1)
    pcm = (data * 32767).astype("<i2")
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(pcm.tobytes())


def main():
    variants = 1
    only = None
    args = sys.argv[1:]
    if "--variants" in args:
        variants = int(args[args.index("--variants") + 1])
    if "--only" in args:
        only = args[args.index("--only") + 1]
    created = 0
    for stem, make in RECIPES.items():
        if only and only not in stem:
            continue
        folder = os.path.join(ROOT, os.path.dirname(stem))
        os.makedirs(folder, exist_ok=True)
        for i in range(1, variants + 1):
            path = os.path.join(folder, f"{os.path.basename(stem)}_{i}.wav")
            if os.path.exists(path):
                continue
            rng = np.random.default_rng(20261003 + zlib.crc32(stem.encode()) % 1000 * 100 + i)
            write(path, make(rng))
            created += 1
            print("created", os.path.relpath(path, ROOT))
    print(created, "files created, existing files are left untouched")


if __name__ == "__main__":
    sys.exit(main())
