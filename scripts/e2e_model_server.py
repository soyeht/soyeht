"""A stand-in model server on the loopback address, for harnesses that run with no login.

It speaks just enough of three model protocols for a real harness to complete a turn: Messages
(`/v1/messages`), Responses (`/v1/responses`) and Chat Completions (`/v1/chat/completions`). It
does not think: an acceptance says what the reply to a prompt is (`ModelServer.script`), and may
hold the reply back to keep the harness's turn running. In the first two protocols the reply may
call a tool first (`Call`).
"""

import json
import sys
import threading
import uuid
from collections.abc import Callable
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOOPBACK = "127.0.0.1"
# What a request that carries no scripted prompt gets: a harness also asks for titles and the like.
UNSCRIPTED = "OK"
# The tool with which one harness loads the tools it names and does not describe.
TOOL_LOOKUP = "ToolSearch"
# A held reply is let go after this, so that a failed run never leaves a request open for ever.
HOLD_SECONDS = 600


@dataclass(frozen=True)
class Call:
    """A call of the tool whose name ends in `tool`, with what `arguments` makes of the prompt."""

    tool: str
    arguments: Callable


@dataclass
class Script:
    """The reply to the prompt that holds `marker`, and the tool call that comes before it."""

    marker: str
    reply: str
    call: Call | None = None
    released: threading.Event = field(default_factory=threading.Event)
    # The texts of the user messages that held the marker, as the harness sent them.
    received: list = field(default_factory=list)

    def release(self):
        self.released.set()


def content_text(content):
    """The words of a message's content, which is a text or a list of typed parts."""
    if isinstance(content, str):
        return content
    return "\n".join(part.get("text") or "" for part in content or [] if isinstance(part, dict))


def user_texts(body):
    """The texts of the user's messages in a request of any of the three protocols, newest first."""
    messages = body.get("messages", body.get("input", []))
    if isinstance(messages, str):
        return [messages]
    return [content_text(message.get("content")) for message in reversed(messages)
            if isinstance(message, dict) and message.get("role") == "user"]


def offered(body):
    """The tools a request offers: (namespace or `None`, name)."""
    for tool in body.get("tools", []):
        inner = tool.get("tools") if tool.get("type") == "namespace" else None
        for each in inner or [tool]:
            named = each.get("function") or each
            yield (tool["name"] if inner else None), named.get("name") or ""


def called_since(body, marker):
    """The names of the tools called after the newest user message that holds `marker`."""
    for item in reversed(body.get("messages", body.get("input", []))):
        parts = item.get("content") if isinstance(item.get("content"), list) else []
        if item.get("role") == "user" and marker in content_text(item.get("content")):
            return
        for part in (item, *parts):
            if part.get("type") in ("tool_use", "function_call"):
                yield part["name"]
        yield from (call["function"]["name"] for call in item.get("tool_calls") or [])


def next_call(body, script):
    """The tool a request is answered with before `script`'s reply: (namespace, name, arguments), or
    `None`. A tool the harness offers only by name is looked up first."""
    call, tools = script.call, list(offered(body))
    if call is None or not tools or any(name.endswith(call.tool) for name in called_since(body, script.marker)):
        return None
    for space, name in tools:
        if name.endswith(call.tool):
            return space, name, call.arguments(script.received[-1])
    if (None, TOOL_LOOKUP) in tools:
        return None, TOOL_LOOKUP, {"query": call.tool, "max_results": 5}
    print(f"no tool {call.tool} among {sorted(name for _, name in tools)}", file=sys.stderr)
    return None


def message_id():
    """A new id for each reply, as a real server gives: a harness records its messages by it, and
    the rendered view would show two replies of one id as one."""
    return f"msg_{uuid.uuid4().hex}"


def messages_events(model, reply):
    message = {"id": message_id(), "type": "message", "role": "assistant", "model": model, "content": [],
               "stop_reason": None, "stop_sequence": None,
               "usage": {"input_tokens": 1, "output_tokens": 1}}
    return [
        {"type": "message_start", "message": message},
        {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
        {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": reply}},
        {"type": "content_block_stop", "index": 0},
        {"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None},
         "usage": {"output_tokens": 1}},
        {"type": "message_stop"},
    ]


def messages_call(model, call):
    _, name, arguments = call
    events = messages_events(model, "")
    events[1]["content_block"] = {
        "type": "tool_use", "id": f"toolu_{uuid.uuid4().hex}", "name": name, "input": {}}
    events[2]["delta"] = {"type": "input_json_delta", "partial_json": json.dumps(arguments)}
    events[4]["delta"]["stop_reason"] = "tool_use"
    return events


def messages_whole(model, reply):
    start = messages_events(model, reply)[0]["message"]
    return {**start, "content": [{"type": "text", "text": reply}], "stop_reason": "end_turn"}


def responses_whole(model, reply):
    item = {"type": "message", "id": message_id(), "role": "assistant", "status": "completed",
            "content": [{"type": "output_text", "text": reply, "annotations": []}]}
    usage = {"input_tokens": 1, "input_tokens_details": {"cached_tokens": 0}, "output_tokens": 1,
             "output_tokens_details": {"reasoning_tokens": 0}, "total_tokens": 2}
    return {"id": "resp_1", "object": "response", "model": model, "status": "completed",
            "output": [item], "usage": usage}


def responses_events(model, reply):
    whole = responses_whole(model, reply)
    return [
        {"type": "response.created", "response": {"id": whole["id"]}},
        {"type": "response.output_item.done", "output_index": 0, "item": whole["output"][0]},
        {"type": "response.completed", "response": whole},
    ]


def responses_call(model, call):
    space, name, arguments = call
    number = uuid.uuid4().hex
    item = {"type": "function_call", "id": f"fc_{number}", "call_id": f"call_{number}",
            "name": name, "arguments": json.dumps(arguments), "status": "completed",
            **({"namespace": space} if space else {})}
    events = responses_events(model, "")
    events[1]["item"] = item
    events[2]["response"]["output"] = [item]
    return events


def completions_chunk(model, delta, finish):
    return {"id": "chatcmpl_1", "object": "chat.completion.chunk", "created": 0, "model": model,
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}}


def completions_events(model, reply):
    return [completions_chunk(model, {"role": "assistant", "content": reply}, None),
            completions_chunk(model, {}, "stop")]


def completions_call(model, call):
    _, name, arguments = call
    called = {"index": 0, "id": f"call_{uuid.uuid4().hex}", "type": "function",
              "function": {"name": name, "arguments": json.dumps(arguments)}}
    return [completions_chunk(model, {"role": "assistant", "tool_calls": [called]}, None),
            completions_chunk(model, {}, "tool_calls")]


def completions_whole(model, reply):
    chunk = completions_chunk(model, {}, "stop")
    message = {"index": 0, "message": {"role": "assistant", "content": reply}, "finish_reason": "stop"}
    return {**chunk, "object": "chat.completion", "choices": [message]}


# The end of each protocol's path: the events of a streamed reply, a reply in one piece, and the
# events of a tool call.
PROTOCOLS = {
    "/messages": (messages_events, messages_whole, messages_call),
    "/responses": (responses_events, responses_whole, responses_call),
    "/chat/completions": (completions_events, completions_whole, completions_call),
}


def encode(path, body, reply, call=None):
    """The answer to a request, `reply` or the tool `call`: its content type and its bytes."""
    path = path.split("?")[0].rstrip("/")
    if path.endswith("/count_tokens"):
        return "application/json", b'{"input_tokens": 1}'
    protocol = next((value for end, value in PROTOCOLS.items() if path.endswith(end)), None)
    if protocol is None:
        return "application/json", b"{}"
    events, whole, tool_call = protocol
    model = str(body.get("model", "stand-in"))
    if not body.get("stream"):
        return "application/json", json.dumps(whole(model, reply)).encode()
    lines = []
    for event in tool_call(model, call) if call else events(model, reply):
        # Chat Completions events have no name; the other two protocols name each one.
        lines.append((f"event: {event['type']}\n" if "type" in event else "")
                     + f"data: {json.dumps(event)}\n\n")
    if events is completions_events:
        lines.append("data: [DONE]\n\n")
    return "text/event-stream", "".join(lines).encode()


class ModelServer:
    def __init__(self):
        self.scripts = []
        outer = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                """The rig prints what failed; the requests of a run are not worth a line each."""

            def answer(self, kind, data):
                self.send_response(200)
                self.send_header("content-type", kind)
                self.send_header("content-length", str(len(data)))
                self.end_headers()
                if self.command != "HEAD":
                    self.wfile.write(data)

            def do_GET(self):
                self.answer("application/json", b'{"object": "list", "data": []}')

            do_HEAD = do_GET

            def do_POST(self):
                body = self.rfile.read(int(self.headers.get("content-length") or 0))
                try:
                    kind, data = outer.reply(self.path, json.loads(body or b"{}"))
                    self.answer(kind, data)
                except ConnectionError:
                    # The harness hung up on a reply it no longer wants (an interrupted turn).
                    self.close_connection = True

        self.server = ThreadingHTTPServer((LOOPBACK, 0), Handler)
        self.server.daemon_threads = True
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    @property
    def url(self):
        return f"http://{LOOPBACK}:{self.server.server_address[1]}"

    def script(self, marker, reply, held=False, call=None):
        """Says the reply to the prompt that holds `marker`; `held` keeps it back until `release`,
        and `call` is the tool that is called before it."""
        script = Script(marker, reply, call)
        if not held:
            script.release()
        self.scripts.append(script)
        return script

    def find(self, body):
        """The script of the newest user message that has one, and that message."""
        for text in user_texts(body):
            for script in reversed(self.scripts):
                if script.marker in text:
                    return script, text
        return None, ""

    def reply(self, path, body):
        script, text = self.find(body)
        if script is None:
            return encode(path, body, UNSCRIPTED)
        script.received.append(text)
        script.released.wait(HOLD_SECONDS)
        return encode(path, body, script.reply, next_call(body, script))

    def close(self):
        for script in self.scripts:
            script.release()
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()
