#!/usr/bin/env python3
"""Asks a configured provider small questions about how it behaves, to confirm what a session log suggests.

  python3 scripts/probe.py stream    <model> [--effort E]   which fields a chat/completions reply streams, and its raw usage
  python3 scripts/probe.py responses <model>                does the Responses API return reasoning items to replay
  python3 scripts/probe.py cache     <model> [--cache-control] [--other-key]
                                                           two identical requests: does the second read from the cache

<model> is an alias from ~/.killi/config.toml (--config changes the file), such as meta/muse-wonder-1.0-contributor.
Each probe sends two or three small synthetic requests (`cache` sends about 6k tokens twice) with the
provider's own key, which is never printed. Providers of type `anthropic` aren't probed: killi already
speaks their cache protocol. Providers of type `commandcode` are probed on the CLI gateway's own
NDJSON API (the wire format of `llm/commandcode.rs`); `responses` doesn't apply to them. `cache` on an
`openai_responses` model sends Responses requests shaped as `llm/responses.rs` sends them
(`instructions`, `prompt_cache_key`). `--other-key` sends the second request under another
`prompt_cache_key`: a read then means the provider's cache isn't keyed by it. A provider's `ca_file` is trusted
as killi trusts it: a root certificate beside the system's.
"""

import argparse
import hashlib
import json
import os
import ssl
import time
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

REASONING_KEYS = ("reasoning_content", "reasoning_details", "reasoning")  # the fields killi reads
BASH = {"name": "bash", "description": "Run a shell command.",
        "parameters": {"type": "object", "properties": {"command": {"type": "string"}}, "required": ["command"]}}
ASK = "Think carefully, then use the bash tool to print the current date."
CA_FILE = None  # the probed provider's `ca_file` (main sets it), as killi adds it: a root beside the system's


def provider_of(config, alias):
    model = config["models"].get(alias)
    if not model:
        raise SystemExit(f"unknown model {alias}; the aliases are under [models] in the config")
    provider = config["providers"][model["provider"]]
    kind = model.get("protocol") or provider["type"]
    if kind == "anthropic":
        raise SystemExit(f"{alias} uses the Anthropic API; killi already handles its caching and thinking")
    if provider.get("api_key_env"):
        key = os.environ.get(provider["api_key_env"])
        if key is None:
            raise SystemExit(f"{alias}'s provider keeps its key in ${provider['api_key_env']}, which isn't set")
    elif "api_key" in provider:
        key = provider["api_key"]
    else:
        raise SystemExit(f"{alias}'s provider has no api_key or api_key_env in config.toml (it signs in another way,"
                         " e.g. a subscription); the probe needs a key-bearing provider")
    base = provider.get("base_url", "https://api.openai.com/v1").rstrip("/")
    headers = {"authorization": "Bearer " + key, "content-type": "application/json", **provider.get("custom_headers", {})}
    ca_file = os.path.expanduser(provider["ca_file"]) if provider.get("ca_file") else None
    return model["model"], kind, base, headers, ca_file


class RateLimited(Exception):
    """A 429 that outlived its retries."""


def post(url, headers, body, rate_limit_retries=0, ndjson=False):
    """Yields each streamed event's JSON: server-sent events, or one JSON object per
    line when `ndjson`. A 429 is retried up to `rate_limit_retries` times, waiting
    20/40/60 s between tries."""
    context = ssl.create_default_context() if CA_FILE else None  # the public roots, plus `ca_file` as killi adds it
    if context is not None:
        context.load_verify_locations(cafile=CA_FILE)
    request = urllib.request.Request(url, data=json.dumps(body).encode(), headers=headers)
    for try_n in range(rate_limit_retries + 1):
        try:
            with urllib.request.urlopen(request, timeout=180, context=context) as reply:
                for raw in reply:
                    line = raw.decode("utf-8", "replace").strip()
                    if ndjson:
                        if line:
                            yield json.loads(line)
                        continue
                    if not line.startswith("data:"):
                        continue
                    data = line[5:].strip()
                    if data == "[DONE]":
                        return
                    yield json.loads(data)
            return
        except urllib.error.HTTPError as e:
            if e.code == 429 and try_n < rate_limit_retries:
                time.sleep(20 * (try_n + 1))
                continue
            if e.code == 429 and rate_limit_retries:
                raise RateLimited(str(e)) from None
            raise SystemExit(f"HTTP {e.code}: {e.read()[:300].decode('utf-8', 'replace')}")


def stream(model, kind, base, headers, effort):
    if kind == "commandcode":
        return stream_commandcode(model, base, headers, effort)
    body = {"model": model, "stream": True, "stream_options": {"include_usage": True}, "max_tokens": 2000,
            "messages": [{"role": "user", "content": ASK}], "tools": [{"type": "function", "function": BASH}]}
    if effort:
        body["reasoning_effort"] = effort
    keys, samples, usage = {}, {}, None
    for event in post(base + "/chat/completions", headers, body):
        usage = event.get("usage") or usage
        for choice in event.get("choices") or []:
            for key, value in (choice.get("delta") or {}).items():
                keys[key] = keys.get(key, 0) + 1
                if value not in (None, "", []) and key not in samples:
                    samples[key] = json.dumps(value, ensure_ascii=False)[:140]
    print("fields streamed:", keys)
    for key, value in samples.items():
        print(f"  {key} = {value}")
    print("usage:", json.dumps(usage))
    billed = ((usage or {}).get("completion_tokens_details") or {}).get("reasoning_tokens", 0)
    sent = [k for k in REASONING_KEYS if k in keys]
    if billed and not sent:
        print(f"VERDICT: {billed} reasoning tokens billed but none streamed, so killi can't keep them on this API. Try `responses`.")
    elif sent:
        print(f"VERDICT: reasoning arrives in {sent}; killi keeps and replays it.")
    else:
        print("VERDICT: no reasoning billed or streamed.")


# Command Code's gateway speaks the CLI's own NDJSON protocol, not chat/completions; the
# constants and shapes below mirror `llm/commandcode.rs` (keep CLI_VERSION in step).
CLI_VERSION = "1.88.5"


def thread_id(key):
    digest = bytearray(hashlib.sha256(key.encode()).digest()[:16])
    digest[6] = (digest[6] & 0x0F) | 0x40
    digest[8] = (digest[8] & 0x3F) | 0x80
    hexed = digest.hex()
    return f"{hexed[:8]}-{hexed[8:12]}-{hexed[12:16]}-{hexed[16:20]}-{hexed[20:]}"


def commandcode_call(model, base, headers, system, ask, thread, effort=None, tools=False, max_tokens=2000, rate_limit_retries=0):
    """One streamed request to the gateway; returns (event type counts, samples, totalUsage)."""
    params = {"model": model, "stream": True, "max_tokens": max_tokens,
              "system": [{"type": "text", "text": system}] if system else [],
              "messages": [{"role": "user", "content": [{"type": "text", "text": ask}]}],
              "tools": [{"name": BASH["name"], "description": BASH["description"], "input_schema": BASH["parameters"]}] if tools else []}
    if effort:
        params["reasoning"] = {"effort": effort}
        params["reasoning_effort"] = effort
    body = {"config": {"workingDir": ".", "date": time.strftime("%Y-%m-%d"), "environment": "darwin",
                       "structure": [], "isGitRepo": False, "currentBranch": "", "mainBranch": "",
                       "gitStatus": "", "recentCommits": []},
            "memory": None, "taste": None, "skills": None, "permissionMode": "auto-accept",
            "threadId": thread, "params": params}
    sent = {**headers, "user-agent": "cli", "x-command-code-version": CLI_VERSION,
            "x-cli-environment": "production", "x-project-slug": "private-killi",
            "x-taste-learning": "false", "x-session-id": thread,
            "traceparent": f"00-{os.urandom(16).hex()}-{os.urandom(8).hex()}-01"}
    events, samples, usage = {}, {}, None
    for event in post(base + "/alpha/generate", sent, body, rate_limit_retries=rate_limit_retries, ndjson=True):
        kind = event.get("type")
        events[kind] = events.get(kind, 0) + 1
        if kind in ("text-delta", "reasoning-delta") and event.get("text") and kind not in samples:
            samples[kind] = event["text"][:140]
        if kind == "error":
            raise SystemExit(f"gateway error event: {json.dumps(event)[:300]}")
        if kind == "finish":
            usage = event.get("totalUsage")
    return events, samples, usage


def stream_commandcode(model, base, headers, effort):
    events, samples, usage = commandcode_call(model, base, headers, "", ASK,
                                             thread_id(f"probe-{int(time.time())}"), effort or "high", tools=True)
    print("events streamed:", events)
    for key, value in samples.items():
        print(f"  {key} = {value}")
    print("usage:", json.dumps(usage))
    billed = max(((usage or {}).get("outputTokenDetails") or {}).get("reasoningTokens", 0),
                 (usage or {}).get("reasoningTokens", 0))
    if billed and "reasoning-delta" not in samples:
        print(f"VERDICT: {billed} reasoning tokens billed but no reasoning-delta text streamed, so killi can't keep them. "
              "The gateway has no second API to switch to; this is the provider's behavior to report, not a config fix.")
    elif "reasoning-delta" in samples:
        print("VERDICT: reasoning arrives as reasoning-delta events; killi keeps and replays it.")
    else:
        print("VERDICT: no reasoning billed or streamed.")


def responses(model, kind, base, headers):
    if kind == "commandcode":
        raise SystemExit("Command Code's gateway has no Responses API; probe it with `stream` or `cache`")
    body = {"model": model, "stream": True, "store": False, "max_output_tokens": 2000,
            "input": [{"role": "user", "content": ASK}], "tools": [{"type": "function", **BASH}],
            "reasoning": {"effort": "high", "summary": "auto"}, "include": ["reasoning.encrypted_content"]}
    seen, items, usage = {}, [], None
    for event in post(base + "/responses", headers, body):
        seen[event.get("type")] = seen.get(event.get("type"), 0) + 1
        if event.get("type") == "response.output_item.done":
            items.append(event["item"])
        if event.get("type") == "response.completed":
            usage = event["response"].get("usage")
    print("events:", seen)
    for item in items:
        shown = {k: (v if len(str(v)) < 50 else str(v)[:47] + "…") for k, v in item.items() if k != "id"}
        print("  item:", json.dumps(shown, ensure_ascii=False))
    print("usage:", json.dumps(usage))
    reasoning = [i for i in items if i.get("type") == "reasoning"]
    if reasoning and any(i.get("encrypted_content") or i.get("summary") for i in reasoning):
        print("VERDICT: reasoning items come back. Set `type = \"openai_responses\"` on the provider (or `protocol` on the model) to keep them.")
    else:
        print("VERDICT: no reasoning items returned on the Responses API.")


def cache_commandcode(model, base, headers, system, tag):
    thread = thread_id("probe-" + tag)
    reads = []
    for attempt in (1, 2):
        try:
            _, _, usage = commandcode_call(model, base, headers, system, "Say ok.", thread,
                                            max_tokens=20, rate_limit_retries=3 if attempt == 2 else 0)
        except RateLimited:
            print("inconclusive: provider rate-limited, so the cache can't be judged this run. Try again later.")
            return
        print(f"request {attempt}:", json.dumps(usage))
        reads.append(max(((usage or {}).get("inputTokenDetails") or {}).get("cacheReadTokens", 0),
                         (usage or {}).get("cachedInputTokens", 0)))
        time.sleep(2)
    if reads[1]:
        print(f"VERDICT: the second request read {reads[1]} tokens from the cache.")
    else:
        print("VERDICT: no cache read on the second request, in the same gateway thread as the first.")


def cache_reads(send, key, other_key):
    """Sends the same request twice, the second under another `prompt_cache_key` when
    `other_key`, and says whether the second read from the cache. `send(key, retries)` returns
    the request's usage and the tokens it read from the cache."""
    reads = []
    for attempt in (1, 2):
        try:
            # The second request is the answer, so it alone retries a rate limit (20/40/60 s);
            # the first stands as sent, like the request it stands in for.
            usage, read = send(key + ("-other" if other_key and attempt == 2 else ""), 3 if attempt == 2 else 0)
        except RateLimited:
            print("inconclusive: provider rate-limited, so the cache can't be judged this run. Try again later.")
            return
        print(f"request {attempt}:", json.dumps(usage))
        reads.append(read)
        time.sleep(2)
    if reads[1] and other_key:
        print(f"VERDICT: the second request read {reads[1]} tokens under another prompt_cache_key: the cache isn't keyed by it.")
    elif reads[1]:
        print(f"VERDICT: the second request read {reads[1]} tokens from the cache.")
    elif other_key:
        print("VERDICT: no cache read under another prompt_cache_key. Run it again without --other-key: a read there means the key routes the cache.")
    else:
        print("VERDICT: no cache read on the second request. Compare the two `cost` fields if the gateway reports one; "
              "if the first request wrote a cache (cache_creation > 0) and the second billed in full, the gateway doesn't serve reads.")


def cache_responses(model, base, headers, system, key, other_key):
    def send(cache_key, retries):
        body = {"model": model, "stream": True, "store": False, "max_output_tokens": 20, "instructions": system,
                "input": [{"role": "user", "content": "Say ok."}], "prompt_cache_key": cache_key}
        usage = None
        for event in post(base + "/responses", headers, body, rate_limit_retries=retries):
            # 20 output tokens can run out mid-reasoning: an incomplete reply bills usage too.
            if event.get("type") in ("response.completed", "response.incomplete"):
                usage = event["response"].get("usage")
        return usage, ((usage or {}).get("input_tokens_details") or {}).get("cached_tokens", 0)
    cache_reads(send, key, other_key)


def cache(model, kind, base, headers, cache_control, other_key=False):
    rules = " ".join(f"Rule {i}: keep answers short and precise, and cite the rule number when it applies." for i in range(1, 330))
    tag = f"[probe {int(time.time())}] "
    if kind == "commandcode":
        if cache_control:
            raise SystemExit("--cache-control marks a chat/completions system message; the Command Code gateway has no such marking")
        if other_key:
            raise SystemExit("--other-key changes prompt_cache_key; the Command Code gateway keys its cache by thread")
        return cache_commandcode(model, base, headers, tag + rules, tag)
    if kind == "openai_responses":
        if cache_control:
            raise SystemExit("--cache-control marks a chat/completions system message; the Responses API has no such marking")
        return cache_responses(model, base, headers, tag + rules, "probe-" + tag, other_key)
    if kind != "openai":
        raise SystemExit("the cache probe speaks chat/completions and Responses; use it on a provider of type `openai`, "
                         "`openai_responses` or `commandcode`")
    system = tag + rules
    if cache_control:
        system = [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}]

    def send(cache_key, retries):
        body = {"model": model, "stream": True, "stream_options": {"include_usage": True}, "max_tokens": 20,
                "prompt_cache_key": cache_key, "messages": [{"role": "system", "content": system}, {"role": "user", "content": "Say ok."}]}
        usage = None
        for event in post(base + "/chat/completions", headers, body, rate_limit_retries=retries):
            usage = event.get("usage") or usage
        details = (usage or {}).get("prompt_tokens_details") or {}
        return usage, max(details.get("cached_tokens", 0), (usage or {}).get("cache_read_input_tokens", 0),
                          (usage or {}).get("prompt_cache_hit_tokens", 0))
    cache_reads(send, "probe-" + tag, other_key)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("probe", choices=["stream", "responses", "cache"])
    parser.add_argument("model")
    parser.add_argument("--config", default=str(Path.home() / ".killi/config.toml"))
    parser.add_argument("--effort")
    parser.add_argument("--cache-control", action="store_true", help="cache: mark the system message with cache_control")
    parser.add_argument("--other-key", action="store_true", help="cache: send the second request under another prompt_cache_key")
    args = parser.parse_args()
    config = tomllib.loads(Path(args.config).read_text())
    global CA_FILE
    model, kind, base, headers, CA_FILE = provider_of(config, args.model)
    print(f"{args.probe} probe of {args.model} ({kind}, {base})")
    if args.probe == "stream":
        stream(model, kind, base, headers, args.effort)
    elif args.probe == "responses":
        responses(model, kind, base, headers)
    else:
        cache(model, kind, base, headers, args.cache_control, args.other_key)


if __name__ == "__main__":
    main()
