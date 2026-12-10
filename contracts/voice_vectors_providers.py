"""The cases of voice-providers.json, written from the rules of docs/contracts/20-voice-loop.md (section 9).

`voice_vectors.py` lays them out. The rules are the cloud speech providers' (the configuration and its
problems, the endpoints, the language code, the vocabulary prompt, the deadline, the pace, the WAV
file, the words of each failure) and the voices of Kokoro. The cases are written for the values of
`x-clientPolicy.voice` (`cloud...`, `speechSpeed...`): a prompt of 600 characters, a deadline of 120
seconds and one for every 64 KiB, at most 3600, a pace from 0.25 to 4.

The values the cases expect are written here by hand, not computed by the code under test: the WAV
files are laid out byte by byte below, and the deadline and the prompt are worked out in Python.
"""

import json
import struct

PROMPT_MAX = 600
DEADLINE_BASE, DEADLINE_CEILING, UPLOAD_RATE = 120, 3600, 65536
SPEED_MIN, SPEED_MAX = 0.25, 4.0


def config(base="https://speech.example.com/v1", requires_key=True, **over):
    value = {
        "id": "cloud.example",
        "name": "Example speech",
        "baseURL": base,
        "transcriptionModel": "listen-1",
        "speechModel": "speak-1",
        "voices": ["river", "stone"],
        "requiresKey": requires_key,
    }
    value.update(over)
    return {key: item for key, item in value.items() if item is not None}


NOT_A_URL = "The address must be a full URL such as https://api.example.com/v1."
NOT_HTTPS = "The address must use https, unless the server runs on this computer or takes no key."
USERINFO = "The address cannot hold a user name or a password. Put the key in the key field."
NO_MODEL = "Name a model the provider uses to transcribe or to speak."
NO_VOICE = "Name at least one voice for speech, or leave the speech model empty."


def case(name, configuration, problem, unencrypted=False, host=None, speech=None, transcriptions=None):
    return {
        "name": name,
        "configuration": configuration,
        "problem": problem,
        "sentUnencrypted": unencrypted,
        "host": host,
        "speechEndpoint": speech,
        "transcriptionEndpoint": transcriptions,
    }


def configurations():
    base = "https://speech.example.com/v1"
    return [
        case("a key travels over https", config(), None, host="speech.example.com",
             speech=base + "/audio/speech", transcriptions=base + "/audio/transcriptions"),
        case("or to localhost", config("http://localhost:8880/v1"), None, host="localhost",
             speech="http://localhost:8880/v1/audio/speech",
             transcriptions="http://localhost:8880/v1/audio/transcriptions"),
        case("or to 127.0.0.1", config("http://127.0.0.1:8880/v1"), None, host="127.0.0.1",
             speech="http://127.0.0.1:8880/v1/audio/speech",
             transcriptions="http://127.0.0.1:8880/v1/audio/transcriptions"),
        case("or to ::1, with its brackets", config("http://[::1]:8880/v1"), None, host="::1",
             speech="http://[::1]:8880/v1/audio/speech",
             transcriptions="http://[::1]:8880/v1/audio/transcriptions"),
        case("localhost in capitals is localhost", config("http://LOCALHOST:8880/v1"), None,
             host="LOCALHOST", speech="http://LOCALHOST:8880/v1/audio/speech",
             transcriptions="http://LOCALHOST:8880/v1/audio/transcriptions"),
        case("a server that wants a key is not reached over plain http", config("http://speech.example.com/v1"),
             NOT_HTTPS, unencrypted=True, host="speech.example.com",
             speech="http://speech.example.com/v1/audio/speech",
             transcriptions="http://speech.example.com/v1/audio/transcriptions"),
        case("nor on the own network", config("http://192.168.1.20:8880/v1"), NOT_HTTPS, unencrypted=True,
             host="192.168.1.20", speech="http://192.168.1.20:8880/v1/audio/speech",
             transcriptions="http://192.168.1.20:8880/v1/audio/transcriptions"),
        case("a name that starts with localhost is not localhost", config("http://localhost.example.com/v1"),
             NOT_HTTPS, unencrypted=True, host="localhost.example.com",
             speech="http://localhost.example.com/v1/audio/speech",
             transcriptions="http://localhost.example.com/v1/audio/transcriptions"),
        case("ftp is never", config("ftp://speech.example.com"), NOT_HTTPS, host="speech.example.com",
             speech="ftp://speech.example.com/audio/speech",
             transcriptions="ftp://speech.example.com/audio/transcriptions"),
        case("an address that is not one", config("not a url"), NOT_A_URL),
        case("an address with no host", config("https:///v1"), NOT_A_URL),
        case("a server that takes no key may be reached over plain http on the own network",
             config("http://192.168.1.20:8880/v1", requires_key=False), None, unencrypted=True,
             host="192.168.1.20", speech="http://192.168.1.20:8880/v1/audio/speech",
             transcriptions="http://192.168.1.20:8880/v1/audio/transcriptions"),
        case("or at a name on a tailnet", config("http://my-machine.tailnet.example:8880/v1", requires_key=False),
             None, unencrypted=True, host="my-machine.tailnet.example",
             speech="http://my-machine.tailnet.example:8880/v1/audio/speech",
             transcriptions="http://my-machine.tailnet.example:8880/v1/audio/transcriptions"),
        case("but never over ftp", config("ftp://192.168.1.20", requires_key=False), NOT_HTTPS,
             host="192.168.1.20", speech="ftp://192.168.1.20/audio/speech",
             transcriptions="ftp://192.168.1.20/audio/transcriptions"),
        case("a provider that only speaks", config(transcriptionModel=None), None, host="speech.example.com",
             speech=base + "/audio/speech", transcriptions=base + "/audio/transcriptions"),
        case("a provider that only listens", config(speechModel="", voices=[]), None,
             host="speech.example.com", speech=base + "/audio/speech",
             transcriptions=base + "/audio/transcriptions"),
        case("a provider needs a model for one of the two", config(speechModel="", transcriptionModel=None),
             NO_MODEL, host="speech.example.com", speech=base + "/audio/speech",
             transcriptions=base + "/audio/transcriptions"),
        case("a voice for speech", config(voices=[]), NO_VOICE, host="speech.example.com",
             speech=base + "/audio/speech", transcriptions=base + "/audio/transcriptions"),
        case("a trailing slash of the base is not doubled", config(base + "/"), None, host="speech.example.com",
             speech=base + "/audio/speech", transcriptions=base + "/audio/transcriptions"),
        case("a base with no path", config("https://speech.example.com"), None, host="speech.example.com",
             speech="https://speech.example.com/audio/speech",
             transcriptions="https://speech.example.com/audio/transcriptions"),
        case("a query stays after the path", config(base + "?api-version=1"), None, host="speech.example.com",
             speech=base + "/audio/speech?api-version=1",
             transcriptions=base + "/audio/transcriptions?api-version=1"),
        case("the port is not the host", config("https://speech.example.com:8443/v1"), None,
             host="speech.example.com", speech="https://speech.example.com:8443/v1/audio/speech",
             transcriptions="https://speech.example.com:8443/v1/audio/transcriptions"),
        case("a user name and a password are refused, whatever the address", config(
            "https://user:pw@speech.example.com:8443/v1"), USERINFO, host="speech.example.com",
             speech="https://user:pw@speech.example.com:8443/v1/audio/speech",
             transcriptions="https://user:pw@speech.example.com:8443/v1/audio/transcriptions"),
        case("a user name is refused before the scheme is judged", config("ftp://user@speech.example.com/v1"),
             USERINFO, host="speech.example.com", speech="ftp://user@speech.example.com/v1/audio/speech",
             transcriptions="ftp://user@speech.example.com/v1/audio/transcriptions"),
        case("a user name alone is refused too", config("https://user@speech.example.com/v1"), USERINFO,
             host="speech.example.com", speech="https://user@speech.example.com/v1/audio/speech",
             transcriptions="https://user@speech.example.com/v1/audio/transcriptions"),
        case("the scheme is read in lowercase, and written so (curl reads no other)",
             config("HTTPS://speech.example.com/v1"), None, host="speech.example.com",
             speech=base + "/audio/speech", transcriptions=base + "/audio/transcriptions"),
    ]


def credentials():
    on = config()
    off = config("http://localhost:8880/v1", requires_key=False)
    return [
        {"name": "the key of the provider", "configuration": on, "vault": {"cloud.example": "sk-test-0123456789"},
         "expect": "key", "reads": 1},
        {"name": "no key", "configuration": on, "vault": {}, "expect": "missingKey", "reads": 1},
        {"name": "an empty key is no key", "configuration": on, "vault": {"cloud.example": ""},
         "expect": "missingKey", "reads": 1},
        {"name": "a server that takes none is not asked for one", "configuration": off, "vault": {},
         "expect": "none", "reads": 0},
        {"name": "an address that cannot be used is refused before the key is read",
         "configuration": config("http://speech.example.com/v1"), "vault": {"cloud.example": "sk-1"},
         "expect": "invalidConfiguration", "reads": 0},
    ]


def requests():
    return {
        "transcriptions": [
            {"name": "the model, the format, the language code and the vocabulary",
             "configuration": config(), "language": "pt-BR", "vocabulary": ["Soyeht", "ptyd"],
             "fields": [["model", "listen-1"], ["response_format", "json"], ["language", "pt"],
                        ["prompt", "Soyeht, ptyd"]]},
            {"name": "no language and no vocabulary leave their fields out", "configuration": config(),
             "language": None, "vocabulary": [],
             "fields": [["model", "listen-1"], ["response_format", "json"]]},
        ],
        "speech": [
            {"name": "the model, the text trimmed, the voice, a wave file and the pace",
             "configuration": config(), "text": "  Good morning.  ", "voice": "stone", "speed": 1.25,
             "body": {"model": "speak-1", "input": "Good morning.", "voice": "stone",
                      "response_format": "wav", "speed": 1.25}},
            {"name": "the first voice of the provider is the default", "configuration": config(),
             "text": "Hi", "voice": None, "speed": 1.0,
             "body": {"model": "speak-1", "input": "Hi", "voice": "river", "response_format": "wav",
                      "speed": 1.0}},
            {"name": "the pace is kept within what the endpoints take", "configuration": config(),
             "text": "Hi", "voice": None, "speed": 10.0,
             "body": {"model": "speak-1", "input": "Hi", "voice": "river", "response_format": "wav",
                      "speed": 4.0}},
        ],
    }


def prompt_cases():
    phrases = [f"phrase-{n}" for n in range(200)]
    text = ""
    for phrase in phrases:
        nxt = phrase if not text else text + ", " + phrase
        if len(nxt) > PROMPT_MAX:
            break
        text = nxt
    return [
        {"name": "phrases are joined by commas", "vocabulary": ["Soyeht", "ptyd"], "prompt": "Soyeht, ptyd"},
        {"name": "no vocabulary is no prompt", "vocabulary": [], "prompt": ""},
        {"name": "a phrase that does not fit ends the prompt, and the ones after it", "vocabulary": [
            "a" * 400, "b" * 300, "c"], "prompt": "a" * 400},
        {"name": "a prompt is not cut in the middle of a phrase",
         "vocabulary": phrases, "prompt": text},
    ]


def hexed(data):
    return data.hex()


def wave(tag=1, channels=1, rate=24000, bits=16, data=b"", extra=b"", declared=None, fmt=True, data_first=False):
    fmt_chunk = b"fmt " + struct.pack("<IHHIIHH", 16, tag, channels, rate, rate * channels * bits // 8,
                                      channels * bits // 8, bits)
    size = len(data) if declared is None else declared
    data_chunk = b"data" + struct.pack("<I", size) + data + (b"\0" if len(data) % 2 else b"")
    body = b"WAVE" + ((data_chunk + fmt_chunk) if data_first else ((fmt_chunk if fmt else b"") + extra + data_chunk))
    return b"RIFF" + struct.pack("<I", len(body)) + body


def pcm16(*values):
    return b"".join(struct.pack("<h", value) for value in values)


def decodes():
    ok = lambda name, data, rate, samples: {"name": name, "hex": hexed(data), "sampleRate": rate, "samples": samples}
    bad = lambda name, data, kind, reason=None: {"name": name, "hex": hexed(data), "error": kind, "reason": reason}
    return [
        ok("16-bit PCM", wave(data=pcm16(0, 16384, -16384, 32767, -32768)), 24000,
           [0.0, 0.5, -0.5, 32767 / 32768, -1.0]),
        ok("32-bit float, clamped, and not a number is silence",
           wave(tag=3, bits=32, rate=16000,
                data=struct.pack("<ffff", 0.25, 2.0, -2.0, float("nan"))), 16000, [0.25, 1.0, -1.0, 0.0]),
        ok("the first channel of two", wave(channels=2, data=pcm16(1000, -1000, 2000, -2000)), 24000,
           [1000 / 32768, 2000 / 32768]),
        ok("a chunk it does not know, padded to an even size", wave(extra=b"LIST" + struct.pack("<I", 3) + b"abc\0",
                                                                  data=pcm16(16384)), 24000, [0.5]),
        ok("a size that is not declared is read to the end", wave(data=pcm16(16384, -16384), declared=0xFFFFFFFF),
           24000, [0.5, -0.5]),
        ok("a size past the end is read to the end", wave(data=pcm16(16384, -16384), declared=1000), 24000,
           [0.5, -0.5]),
        bad("not a WAV file", b"ID3 mp3 bytes", "unsupportedAudio", "not a WAV file"),
        bad("a file that is too short", b"RIFF", "unsupportedAudio", "not a WAV file"),
        bad("no data chunk", wave(data=b"")[:36], "unsupportedAudio", "no audio data"),
        bad("data before the format", wave(data=pcm16(1), data_first=True), "unsupportedAudio", "no format"),
        bad("8-bit PCM", wave(bits=8, data=b"\x80\x90"), "unsupportedAudio", "format 1 with 8 bits"),
        bad("a compressed format", wave(tag=7, bits=8, data=b"\x01\x02"), "unsupportedAudio", "format 7 with 8 bits"),
        bad("a rate that is not speech", wave(rate=4000, data=pcm16(1, 2)), "unsupportedAudio", "invalid format"),
        bad("a rate that is too high", wave(rate=200000, data=pcm16(1, 2)), "unsupportedAudio", "invalid format"),
        bad("no channel", wave(channels=0, data=pcm16(1, 2)), "unsupportedAudio", "invalid format"),
        bad("no sample", wave(data=b""), "noAudio"),
    ]


def encodes():
    out = []
    for name, rate, samples, values in [
        ("silence, full scale, the clamp and what is not a number", 16000,
         [0.0, 1.0, -1.0, 2.0, -2.0, "nan"], [0, 32767, -32767, 32767, -32767, 0]),
        ("a quarter and a thousandth", 24000, [0.25, -0.25, 0.001], [8192, -8192, 33]),
    ]:
        out.append({"name": name, "sampleRate": rate, "samples": samples, "hex": hexed(
            b"RIFF" + struct.pack("<I", 36 + 2 * len(values)) + b"WAVEfmt "
            + struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16) + b"data"
            + struct.pack("<I", 2 * len(values)) + pcm16(*values))})
    return out


def errors():
    return [
        {"error": "invalidConfiguration", "text": NOT_A_URL},
        {"error": "missingKey", "text": "Add the provider's API key first."},
        {"error": "rejected 401", "text": "The provider did not accept the key."},
        {"error": "rejected 403", "text": "The provider did not accept the key."},
        {"error": "rejected 429", "text": "The provider is limiting requests. Try again in a moment."},
        {"error": "rejected 500", "text": "The provider answered with an error (HTTP 500)."},
        {"error": "redirected", "text": "The provider's address redirects to another one. Enter the address the "
                                        "provider gives for its API; a recording, a text or a key is never sent to a "
                                        "different one."},
        {"error": "responseTooLarge", "text": "The provider's answer is too large."},
        {"error": "timedOut", "text": "The provider did not answer in time."},
        {"error": "badResponse", "text": "The provider's answer could not be read."},
        {"error": "notOffered", "text": "This provider does not offer that."},
        {"error": "emptyText", "text": "There is nothing to say."},
        {"error": "noVoice", "text": "No voice is available for this language."},
        {"error": "noAudio", "text": "The voice returned no audio."},
        {"error": "unsupportedAudio not a WAV file", "text": "The voice returned audio that cannot be read: not a WAV file"},
    ]


def deadlines():
    out = []
    for size in (0, 65536, 19_200_000, 10**12):
        out.append({"bytes": size, "seconds": min(DEADLINE_CEILING, DEADLINE_BASE + size / UPLOAD_RATE)})
    return out


def kokoro_voices():
    names = {
        "af": ["heart", "alloy", "aoede", "bella", "jessica", "kore", "nicole", "nova", "river", "sarah", "sky"],
        "am": ["adam", "echo", "eric", "fenrir", "liam", "michael", "onyx", "puck", "santa"],
        "bf": ["alice", "emma", "isabella", "lily"],
        "bm": ["daniel", "fable", "george", "lewis"],
    }
    voices = []
    for prefix, people in names.items():
        for person in people:
            voices.append({
                "id": f"{prefix}_{person}",
                "name": person.capitalize(),
                "language": "en-GB" if prefix[0] == "b" else "en-US",
            })
    return voices


def saved():
    """A configuration as a client saves it: the Apple clients' `Codable` shape, an empty value left out."""
    full = {
        "id": "cloud.full", "name": "Full", "baseURL": "https://api.example.com/v1",
        "transcriptionModel": "whisper-1", "speechModel": "tts-1", "voices": ["alloy", "echo"],
        "languages": ["en-US", "pt-BR"], "requiresKey": True, "termsURL": "https://example.com/terms",
    }
    minimal = {
        "id": "cloud.minimal", "name": "Minimal", "baseURL": "http://localhost:8880/v1",
        "voices": [], "languages": ["en-US"], "requiresKey": False,
        "speechModel": "kokoro",
    }
    return [full, minimal]


def slugs():
    """The readable part of a provider's id: ASCII letters and digits only, since the key store names a file
    by the id; every other character, in any script, separates words; never empty, at most 24 characters, and
    never ending on the separator a cut falls after."""
    return [
        {"name": "My Provider!", "slug": "my-provider"},
        {"name": "  --  ", "slug": "provider"},
        {"name": "A_B C", "slug": "a-b-c"},
        {"name": "Speech 2", "slug": "speech-2"},
        {"name": "UPPER Case", "slug": "upper-case"},
        {"name": "Transcri\u00e7\u00e3o", "slug": "transcri-o"},
        {"name": "\u00c1udio local", "slug": "udio-local"},
        {"name": "\u97f3\u58f0", "slug": "provider"},
        {"name": "\u0130stanbul speech", "slug": "stanbul-speech"},
        {"name": "a" * 40, "slug": "a" * 24},
        {"name": "one two three four five six seven", "slug": "one-two-three-four-five"},
        {"name": "ab cd ef gh ij kl mn op qr st", "slug": "ab-cd-ef-gh-ij-kl-mn-op"},
    ]


GOOD_FORM = {
    "name": "My Provider", "address": "https://speech.example.com/v1", "hearingModel": "listen-1",
    "speechModel": "speak-1", "voices": "river, stone", "requiresKey": True, "key": "sk-test-1",
}


def form(**over):
    return {**GOOD_FORM, **over}


def made(**over):
    """The configuration a form makes: its fields trimmed, an empty model left out."""
    return {
        "name": "My Provider", "baseURL": "https://speech.example.com/v1", "transcriptionModel": "listen-1",
        "speechModel": "speak-1", "voices": ["river", "stone"], "requiresKey": True, **over,
    }


def forms():
    """What a form makes, or the sentence that says why not (the Apple clients' and this one's alike)."""
    no_key = "The key cannot be empty or contain blanks."
    def refused(name, why, sentence):
        return {"name": name, "form": form(**why), "problem": sentence, "configuration": None}
    return [
        {"name": "a good form", "form": form(), "problem": None, "configuration": made()},
        {"name": "blanks around the fields are dropped",
         "form": form(name="  My Provider \n", address=" https://speech.example.com/v1 ", hearingModel=" listen-1 ",
                      speechModel="\tspeak-1 ", voices=" river ,\nstone\n river ", key="  sk-test-1  "),
         "problem": None, "configuration": made()},
        {"name": "a provider that only hears needs no voice", "form": form(speechModel="", voices=""),
         "problem": None, "configuration": made(speechModel=None, voices=[])},
        {"name": "a server on this computer takes no key",
         "form": form(address="http://localhost:8880/v1", requiresKey=False, key=""), "problem": None,
         "configuration": made(baseURL="http://localhost:8880/v1", requiresKey=False)},
        refused("no name", {"name": "   "}, "Give the provider a name."),
        refused("no key", {"key": ""}, "Paste the provider's API key."),
        refused("a key of blanks", {"key": "   "}, no_key),
        refused("a key with a blank inside", {"key": "sk test"}, no_key),
        refused("an address that is not a URL", {"address": "speech.example.com"}, NOT_A_URL),
        refused("plain http to another computer with a key", {"address": "http://speech.example.com/v1"}, NOT_HTTPS),
        refused("a user name in the address", {"address": "https://user:pw@speech.example.com/v1"}, USERINFO),
        refused("no model at all", {"hearingModel": "", "speechModel": "", "voices": ""}, NO_MODEL),
        refused("speech with no voice", {"voices": " , "}, NO_VOICE),
    ]


def voice_lists():
    """The voices a form's text names: separated by commas or lines, trimmed, each once, in order."""
    return [
        {"text": "river, stone\nriver", "voices": ["river", "stone"]},
        {"text": " a ,, b\r\nc ", "voices": ["a", "b", "c"]},
        {"text": "", "voices": []},
        {"text": " , \n ", "voices": []},
    ]


def offers():
    """What a screen says a provider does, from the models it names."""
    both, hears, speaks = "Hears and speaks", "Hears", "Speaks"
    return [
        {"transcriptionModel": "listen-1", "speechModel": "speak-1", "label": both},
        {"transcriptionModel": "listen-1", "speechModel": None, "label": hears},
        {"transcriptionModel": "listen-1", "speechModel": "", "label": hears},
        {"transcriptionModel": None, "speechModel": "speak-1", "label": speaks},
    ]


def disclosures():
    """The sentence that says what a cloud provider receives, before the first use."""
    def one(sends, sentence, host="speech.example.com", unencrypted=False):
        return {"host": host, "sends": sends, "sentUnencrypted": unencrypted, "sentence": sentence}
    return [
        one(["audio", "vocabulary"], "Sends your voice, your vocabulary to speech.example.com."),
        one(["text"], "Sends the words it speaks or hears to speech.example.com."),
        one(["audio", "vocabulary", "text"],
            "Sends your voice, your vocabulary, the words it speaks or hears to speech.example.com."),
        one(["text"], "Sends the words it speaks or hears to 192.168.1.20. It is sent over plain HTTP: others can "
            "read it.", host="192.168.1.20", unencrypted=True),
    ]


def lists():
    """The saved list as a client reads it, and what a change keeps: an entry it cannot read, a field it does
    not know, and a file that is not a list at all (never written over, and no key written for it)."""
    cannot_read = "{} saved cloud provider(s) could not be read and are kept as they are."
    locked = "The saved cloud providers could not be read, so they are left as they are."
    refused = "The saved cloud providers could not be read, so nothing was changed."
    a = {"id": "cloud.a", "name": "A", "baseURL": "https://a.example.com/v1", "transcriptionModel": "listen-1",
         "voices": [], "languages": ["en-US"], "requiresKey": True, "futureField": {"keep": True}}
    b = {"id": "cloud.b", "name": "B", "baseURL": "http://localhost:8880/v1", "speechModel": "kokoro",
         "voices": ["af"], "languages": ["en-US"], "requiresKey": False}
    c = {"id": "cloud.c", "kind": "something else", "from": "a later version"}
    keeps = [{"id": "cloud.a", "field": "futureField", "value": {"keep": True}},
             {"id": "cloud.c", "field": "from", "value": "a later version"}]
    def one(name, saved, ids, failure, add="ok", keeps=()):
        return {"name": name, "saved": saved, "ids": ids, "failure": failure, "add": add, "keeps": list(keeps)}
    return [
        one("no saved list is no providers", None, [], None),
        one("two providers read as they were saved", [a, b], ["cloud.a", "cloud.b"], None),
        one("an entry this version cannot read is kept, and so is a field it does not know", [a, c], ["cloud.a"],
            cannot_read.format(1), keeps=keeps),
        one("a saved file that is not a list is left as it is", {"not": "a list"}, [], locked, add=refused),
        one("a list of other things is no providers and is kept", [1, "two"], [], cannot_read.format(2)),
    ]


DATA = {
    "policy": "x-clientPolicy.voice",
    "configurations": configurations(),
    "saved": saved(),
    "slugs": slugs(),
    "forms": forms(),
    "voiceLists": voice_lists(),
    "offers": offers(),
    "disclosures": disclosures(),
    "lists": lists(),
    "credentials": credentials(),
    "requests": requests(),
    "primaryLanguages": [
        {"tag": "pt-BR", "code": "pt"},
        {"tag": "en_US", "code": "en"},
        {"tag": "ja", "code": "ja"},
        {"tag": "ZH-hans-CN", "code": "zh"},
        {"tag": "-x", "code": "x"},
        {"tag": "", "code": None},
    ],
    "prompts": prompt_cases(),
    "deadlines": deadlines(),
    "speeds": [
        {"speed": 1.25, "kept": 1.25},
        {"speed": 0.0, "kept": 0.25},
        {"speed": -3.0, "kept": 0.25},
        {"speed": 10.0, "kept": 4.0},
        {"speed": None, "kept": 1.0},
    ],
    "decodes": decodes(),
    "encodes": encodes(),
    "errors": errors(),
    "kokoroVoices": kokoro_voices(),
}

def lay_out(value, indent=0):
    """The file as lines: a group is a list with a case on each line, which keeps a case whole."""
    pad = "  " * (indent + 1)
    one = lambda item: json.dumps(item, ensure_ascii=False)
    if isinstance(value, dict):
        rows = [f"{pad}{one(key)}: {lay_out(item, indent + 1)}" for key, item in value.items()]
        return "{\n" + ",\n".join(rows) + "\n" + "  " * indent + "}"
    if isinstance(value, list) and any(isinstance(item, (dict, list)) for item in value):
        rows = [f"{pad}{one(item)}" for item in value]
        return "[\n" + ",\n".join(rows) + "\n" + "  " * indent + "]"
    return one(value)


TEXT = lay_out(DATA) + "\n"
