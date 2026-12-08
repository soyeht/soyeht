"""Writes the reference values of the Rust ONNX voice models (`apps/desktop/crates/soyeht-voice-models`).

    uv run --with onnxruntime==1.32.0 --with numpy --with transformers python \
        apps/desktop/crates/soyeht-voice-models/tests/data/reference.py MODELS_DIR \
        apps/desktop/crates/soyeht-voice-models/tests/data/onnx_reference.json

MODELS_DIR holds `silero_vad.onnx` and `smart-turn-v3.2-cpu.onnx`, the pinned files of
`soyeht_voice_models::catalogue`. The values are what the models' own code computes: the pipecat
`inference.py` of Smart Turn (padding, `WhisperFeatureExtractor(chunk_length=8)`, the model) and the
`OnnxWrapper` of snakers4/silero-vad. The waveforms are rebuilt, sample for sample, by the Rust tests, so
the Rust log-mel features and the Rust use of both models are compared with the reference's own.
"""

import json
import math
import sys

import numpy as np
import onnxruntime
from transformers import WhisperFeatureExtractor

WINDOW = 8 * 16000


def lcg_noise(count, seed):
    """A 32-bit linear congruential generator, in [-1, 1): the same integers in every language."""
    state, out = seed, np.empty(count, dtype=np.float64)
    for index in range(count):
        state = (state * 1664525 + 1013904223) & 0xFFFFFFFF
        out[index] = state / 2147483648.0 - 1.0
    return out


def waveform(count, seed):
    """A voiced-sounding signal: two harmonics under a slow envelope, and a little noise."""
    i = np.arange(count, dtype=np.float64)
    envelope = 0.5 + 0.5 * np.sin(2 * math.pi * 1.7 * i / 16000)
    voice = 0.25 * envelope * (
        np.sin(2 * math.pi * 140 * i / 16000) + 0.5 * np.sin(2 * math.pi * 420 * i / 16000)
    )
    return (voice + 0.02 * lcg_noise(count, seed)).astype(np.float32)


def padded(audio):
    """`truncate_audio_to_last_n_seconds` of the model's own code."""
    if len(audio) > WINDOW:
        return audio[-WINDOW:]
    return np.pad(audio, (WINDOW - len(audio), 0)) if len(audio) < WINDOW else audio


def smart_turn(models):
    extractor = WhisperFeatureExtractor(chunk_length=8)
    session = onnxruntime.InferenceSession(f"{models}/smart-turn-v3.2-cpu.onnx")
    cases = []
    for name, count, seed in [("short", 24000, 7), ("long", 160000, 11), ("exact", WINDOW, 3)]:
        features = extractor(
            padded(waveform(count, seed)), sampling_rate=16000, return_tensors="np",
            padding="max_length", max_length=WINDOW, truncation=True, do_normalize=True,
        ).input_features.astype(np.float32)
        probability = float(session.run(None, {"input_features": features})[0][0].item())
        picks = {f"{m}:{t}": round(float(features[0, m, t]), 6)
                 for t in (0, 1, 100, 399, 400, 799) for m in (0, 5, 40, 79)}
        cases.append({
            "name": name, "samples": count, "seed": seed, "probability": round(probability, 7),
            "mean": round(float(features.mean()), 7), "min": round(float(features.min()), 7),
            "max": round(float(features.max()), 7), "picks": picks,
        })
    return cases


def silero(models):
    session = onnxruntime.InferenceSession(f"{models}/silero_vad.onnx")
    audio = waveform(16000 * 3, 5)
    state = np.zeros((2, 1, 128), dtype=np.float32)
    context = np.zeros((1, 64), dtype=np.float32)
    probabilities = []
    for index in range(len(audio) // 512):
        frame = np.concatenate([context, audio[index * 512:(index + 1) * 512][None, :]], axis=1)
        output, state = session.run(
            None, {"input": frame, "state": state, "sr": np.array(16000, dtype=np.int64)})
        context = frame[:, -64:]
        probabilities.append(round(float(output[0][0]), 7))
    return {"samples": len(audio), "seed": 5, "probabilities": probabilities}


def main(models, out):
    text = json.dumps({
        "generatedBy": "apps/desktop/crates/soyeht-voice-models/tests/data/reference.py with onnxruntime " + onnxruntime.__version__,
        "smartTurn": smart_turn(models),
        "silero": silero(models),
    }, indent=1)
    with open(out, "w") as file:
        file.write(text + "\n")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
