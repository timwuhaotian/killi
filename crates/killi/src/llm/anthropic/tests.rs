use super::*;

#[test]
fn signature_retry_omits_only_the_named_block() {
    let request = json!({"messages": [{"role": "assistant", "content": [
        {"type": "thinking", "signature": "bad"},
        {"type": "thinking", "signature": "keep"},
        {"type": "text", "text": "answer"}
    ]}]});
    let mut body = serde_json::to_vec(&request).unwrap();
    assert!(
        omit_rejected_thinking(
            &mut body,
            "messages.0.content.2: Invalid `signature` in `thinking` block",
        )
        .is_none()
    );
    assert_eq!(
        omit_rejected_thinking(
            &mut body,
            "messages.0.content.0: Invalid `signature` in `thinking` block",
        ),
        Some("bad".to_string())
    );
    let retry: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        retry["messages"][0]["content"],
        json!([
            request["messages"][0]["content"][1],
            request["messages"][0]["content"][2]
        ])
    );
}

#[test]
fn claude_versions_pick_thinking_and_limits() {
    let opus = ClaudeVersion::parse("claude-opus-5-5").unwrap();
    assert!(!opus.budget_thinking());
    assert_eq!(opus.max_tokens(), 128_000);
    let sonnet = ClaudeVersion::parse("claude-sonnet-4-5-20250929").unwrap();
    assert!(sonnet.budget_thinking());
    assert_eq!(sonnet.max_tokens(), 64_000);
    assert!(ClaudeVersion::parse("MiniMax-M3.1-Flash").is_none());
}

#[test]
fn only_adaptive_claude_compactions_drop_signed_thinking() {
    assert!(drops_signed_thinking("claude-opus-4-6"));
    assert!(drops_signed_thinking("anthropic/claude-sonnet-5-1"));
    assert!(!drops_signed_thinking("claude-sonnet-4-5-20250929"));
    assert!(!drops_signed_thinking("kimi-k2-0905-preview"));
    assert!(!drops_signed_thinking("MiniMax-M3.1-Flash"));
}

#[test]
fn history_converts_with_merged_tool_results_and_one_cache_breakpoint() {
    let history = vec![
        json!({"role": "user", "content": "fix it"}),
        json!({"role": "assistant", "reasoning_items": [{"type": "thinking", "thinking": "hm", "signature": "sig"}],
               "tool_calls": [
                   {"id": "a", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"x\"}"}},
                   {"id": "b", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"y\"}"}}]}),
        json!({"role": "tool", "tool_call_id": "a", "content": "one"}),
        json!({"role": "tool", "tool_call_id": "b", "content": ""}),
        json!({"role": "user", "content": "<system-reminder>note</system-reminder>"}),
    ];
    let out = convert_messages(&history, true, true, &Default::default(), &HashSet::new());
    assert_eq!(out.len(), 3);
    assert_eq!(
        out[1]["content"][0],
        json!({"type": "thinking", "thinking": "hm", "signature": "sig"})
    );
    assert_eq!(out[1]["content"][1]["input"], json!({"path": "x"}));
    let user = out[2]["content"].as_array().unwrap();
    assert_eq!(user.len(), 3);
    assert_eq!(user[1]["content"], "(empty)");
    assert_eq!(user[2]["cache_control"], json!({"type": "ephemeral"}));
    assert!(user[0].get("cache_control").is_none());
}

#[test]
fn a_prompt_and_its_pasted_images_are_one_user_turn() {
    let history = vec![
        json!({"role": "user", "content": "what is [Image #1]"}),
        json!({"role": "user", "content": [
            {"type": "text", "text": "[Image #1]:"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}]}),
    ];
    let out = convert_messages(&history, true, true, &Default::default(), &HashSet::new());
    assert_eq!(out.len(), 1);
    let blocks = out[0]["content"].as_array().unwrap();
    assert_eq!(blocks[1], json!({"type": "text", "text": "[Image #1]:"}));
    assert_eq!(
        blocks[2]["source"],
        json!({"type": "base64", "media_type": "image/png", "data": "AAAA"})
    );
}

#[test]
fn images_become_text_when_the_model_cannot_see_them() {
    let history = vec![json!({"role": "user", "content": [
        {"type": "text", "text": "look"},
        {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}},
    ]})];
    let out = convert_messages(&history, true, false, &Default::default(), &HashSet::new());
    let blocks = out[0]["content"].as_array().unwrap();
    assert!(
        blocks.iter().all(|block| block["type"] != "image"),
        "{blocks:?}"
    );
    assert!(
        blocks
            .iter()
            .any(|block| block["text"] == crate::llm::IMAGE_OMITTED),
        "{blocks:?}"
    );
    assert_eq!(
        history[0]["content"][1]["type"], "image_url",
        "history itself stays as sent"
    );
}

#[test]
fn unsigned_thinking_is_dropped_only_for_claude() {
    let message = json!({"role": "assistant", "reasoning_content": "plan", "content": "ok"});
    assert_eq!(
        assistant_blocks(&message, false, &Default::default(), &HashSet::new())[0],
        json!({"type": "thinking", "thinking": "plan"})
    );
    assert_eq!(
        assistant_blocks(&message, true, &Default::default(), &HashSet::new()).len(),
        1
    );
}

#[test]
fn chat_reasoning_items_do_not_hide_scalar_reasoning_from_anthropic() {
    let message = json!({
        "role": "assistant",
        "reasoning_content": "plan",
        "reasoning_items": [{"type": "reasoning.text", "text": "plan"}],
        "content": "ok"
    });
    assert_eq!(
        assistant_blocks(&message, false, &Default::default(), &HashSet::new())[0],
        json!({"type": "thinking", "thinking": "plan"})
    );
}

#[test]
fn whitespace_only_assistant_text_is_skipped() {
    let message = json!({
        "role": "assistant",
        "content": "  \n  ",
        "tool_calls": [
            {"id": "a", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"x\"}"}}
        ]
    });
    let blocks = assistant_blocks(&message, true, &Default::default(), &HashSet::new());
    assert_eq!(
        blocks.len(),
        1,
        "whitespace text is not a block Anthropics accepts: {blocks:?}"
    );
    assert_eq!(blocks[0]["type"], "tool_use");
    assert!(
        assistant_blocks(
            &json!({"role": "assistant", "content": " \n "}),
            true,
            &Default::default(),
            &HashSet::new()
        )
        .is_empty()
    );
}

#[test]
fn stream_assembles_thinking_text_and_tool_calls() {
    let mut parser = Parser::default();
    let mut reply = Reply::default();
    let mut sink = |_: Delta| {};
    let events = [
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 5, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 0}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "plan"}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "s1"}}),
        json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Reading."}}),
        json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": "t1", "name": "read", "input": {}}}),
        json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "{\"path\":"}}),
        json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "\"a\"}"}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 9}}),
        json!({"type": "message_stop"}),
    ];
    for event in &events {
        parser.event(event, &mut reply, &mut sink).ok().unwrap();
    }
    parser.finish(&mut reply).unwrap();
    assert_eq!(
        reply.reasoning_items[0],
        json!({"type": "thinking", "thinking": "plan", "signature": "s1"})
    );
    assert_eq!(reply.text, "Reading.");
    assert_eq!(reply.tool_calls[0].arguments, "{\"path\":\"a\"}");
    assert_eq!(reply.finish_reason.as_deref(), Some("tool_calls"));
    assert_eq!(
        (
            reply.usage.prompt,
            reply.usage.cached,
            reply.usage.completion
        ),
        (105, 100, 9)
    );
}

#[test]
fn thinking_and_signature_deltas_add_up() {
    let mut parser = Parser::default();
    let mut reply = Reply::default();
    let mut sink = |_: Delta| {};
    parser.event(&json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}}), &mut reply, &mut sink).ok().unwrap();
    for part in ["a", "b", "c"] {
        parser.event(&json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": part}}), &mut reply, &mut sink).ok().unwrap();
        parser.event(&json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": part.to_uppercase()}}), &mut reply, &mut sink).ok().unwrap();
    }
    assert_eq!(
        reply.reasoning_items[0],
        json!({"type": "thinking", "thinking": "abc", "signature": "ABC"})
    );
    assert_eq!(reply.reasoning, "abc");
}

#[test]
fn max_tokens_is_capped_by_remaining_context() {
    let model = ResolvedModel {
        alias: "m".into(),
        model: "compatible".into(),
        display_name: None,
        protocol: crate::config::Protocol::Anthropic,
        base_url: String::new(),
        api_key: String::new(),
        headers: Default::default(),
        tool_names: Default::default(),
        session_header: None,
        ca_file: None,
        max_output: Some(4_000),
        context_window: Some(2_000),
        capabilities: Default::default(),
        thinking: Thinking::Off,
        cache_control: false,
        plan: None,
    };
    let messages = vec![json!({"role": "user", "content": "hello"})];
    let expected = super::cap_output(&model, &messages, &[], 4_000);
    assert_eq!(max_tokens(&model, None, &messages, &[]), expected);
    assert!(expected < 2_000);
}

#[test]
fn message_stop_is_required() {
    let mut parser = Parser::default();
    let mut reply = Reply::default();
    let mut sink = |_: Delta| {};
    parser
        .event(
            &json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
            &mut reply,
            &mut sink,
        )
        .unwrap();
    assert!(parser.finish(&mut reply).unwrap_err().retryable);
    parser
        .event(&json!({"type": "message_stop"}), &mut reply, &mut sink)
        .unwrap();
    parser.finish(&mut reply).unwrap();
}

#[test]
fn thinking_budget_leaves_visible_output_even_at_tiny_limits() {
    let budget = |max| thinking_params(&Thinking::On, true, max);
    assert_eq!(budget(1)[0].1, json!({"type": "disabled"}));
    assert_eq!(budget(1_024)[0].1, json!({"type": "disabled"}));
    assert_eq!(budget(1_025)[0].1["budget_tokens"], 1_024);
    assert_eq!(budget(2_000)[0].1["budget_tokens"], 1_999);
    assert_eq!(budget(64_000)[0].1["budget_tokens"], 32_000);
}

#[test]
fn minimax_usage_in_message_delta_wins() {
    let mut parser = Parser::default();
    let mut reply = Reply::default();
    let mut sink = |_: Delta| {};
    let events = [
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 0, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 2200}}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"input_tokens": 2, "output_tokens": 2, "cache_read_input_tokens": 2198}}),
    ];
    for event in &events {
        parser.event(event, &mut reply, &mut sink).ok().unwrap();
    }
    assert_eq!((reply.usage.prompt, reply.usage.cached), (2200, 2198));
}

#[test]
fn a_cache_count_is_unreported_unless_a_usage_block_names_one() {
    let usage_of = |first: Value| {
        let mut parser = Parser::default();
        let mut reply = Reply::default();
        let mut sink = |_: Delta| {};
        for event in [
            first,
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 2}}),
        ] {
            parser.event(&event, &mut reply, &mut sink).ok().unwrap();
        }
        (
            reply.usage.cache_reported,
            reply.usage.cached,
            reply.usage.prompt,
        )
    };
    assert_eq!(
        usage_of(json!({"type": "message_start", "message": {"usage": {"input_tokens": 30}}})),
        (false, 0, 30)
    );
    assert_eq!(
        usage_of(json!({"type": "message_start", "message": {"usage": {
            "input_tokens": 3, "cache_creation_input_tokens": 5, "cache_read_input_tokens": 22,
        }}})),
        (true, 22, 30)
    );
    assert_eq!(
        usage_of(json!({"type": "message_start", "message": {"usage": {
            "input_tokens": 30, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0,
        }}})),
        (true, 0, 30),
        "a zero the provider sent is a count"
    );
}

#[test]
fn mapped_tool_names_go_out_and_come_back() {
    let model = ResolvedModel {
        alias: "m".into(),
        model: "claude-haiku-5-5".into(),
        display_name: None,
        protocol: crate::config::Protocol::Anthropic,
        base_url: "http://localhost".into(),
        api_key: String::new(),
        headers: Default::default(),
        tool_names: BTreeMap::from([("web_search".to_string(), "search_web".to_string())]),
        session_header: None,
        ca_file: None,
        max_output: None,
        context_window: None,
        capabilities: Default::default(),
        thinking: Thinking::Off,
        cache_control: false,
        plan: None,
    };
    let messages = vec![
        json!({"role": "assistant", "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "web_search", "arguments": "{\"q\":\"x\"}"}}]}),
    ];
    let tools = vec![
        json!({"type": "function", "function": {"name": "web_search", "description": "Search", "parameters": {}}}),
    ];
    let prepared = prepare(&model, &messages, &tools, &HashSet::new()).unwrap();
    let body: Value = serde_json::from_slice(&prepared.body).unwrap();
    assert_eq!(body["tools"][0]["name"], "search_web");
    assert_eq!(body["messages"][0]["content"][0]["name"], "search_web");

    let mut parser = Parser::new(&model.tool_names);
    let mut reply = Reply::default();
    let mut sink = |_: Delta| {};
    for event in [
        json!({"type": "message_start", "message": {"usage": {}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "c2", "name": "search_web"}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{}"}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}}),
        json!({"type": "message_stop"}),
    ] {
        parser.event(&event, &mut reply, &mut sink).unwrap();
    }
    parser.finish(&mut reply).unwrap();
    assert_eq!(
        reply.tool_calls[0].name, "web_search",
        "the call comes back under killi's name"
    );
}

fn mid_stream(kind: &str, message: &str) -> Failure {
    let event = json!({"type": "error", "error": {"type": kind, "message": message}});
    Parser::default()
        .event(&event, &mut Reply::default(), &mut |_: Delta| {})
        .unwrap_err()
}

#[test]
fn errors_mid_stream_are_classified_by_type_and_text() {
    let limited = mid_stream("rate_limit_error", "slow down");
    assert_eq!(
        (limited.kind, limited.retryable),
        (ErrorKind::RateLimited, true)
    );
    let busy = mid_stream("overloaded_error", "Overloaded");
    assert_eq!((busy.kind, busy.retryable), (ErrorKind::Other, true));
    let down = mid_stream("service_unavailable_error", "Service unavailable");
    assert_eq!((down.kind, down.retryable), (ErrorKind::Other, true));
    let long = mid_stream(
        "invalid_request_error",
        "prompt is too long: 210000 tokens > 200000 maximum",
    );
    assert_eq!((long.kind, long.retryable), (ErrorKind::Overflow, false));
    let bad = mid_stream("invalid_request_error", "messages: roles must alternate");
    assert_eq!((bad.kind, bad.retryable), (ErrorKind::Invalid, false));
    let key = mid_stream("authentication_error", "invalid x-api-key");
    assert_eq!((key.kind, key.retryable), (ErrorKind::Auth, false));
    let unknown = mid_stream("not_found_error", "model: claude-9");
    assert_eq!((unknown.kind, unknown.retryable), (ErrorKind::Other, false));
}

#[test]
fn stop_reasons_past_the_window_or_refused_are_classified() {
    let stopped = |text: &str, reason: &str| {
        let mut parser = Parser::default();
        let mut reply = Reply::default();
        let mut sink = |_: Delta| {};
        let events = [
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text"}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}),
            json!({"type": "message_delta", "delta": {"stop_reason": reason}}),
            json!({"type": "message_stop"}),
        ];
        for event in &events {
            parser.event(event, &mut reply, &mut sink).unwrap();
        }
        parser.finish(&mut reply).unwrap();
        super::super::validate_reply(reply)
    };
    let kept = stopped("a long answer", "model_context_window_exceeded").unwrap();
    assert_eq!(kept.finish_reason.as_deref(), Some("length"));
    let full = stopped("", "model_context_window_exceeded").unwrap_err();
    assert_eq!(full.kind, ErrorKind::Overflow);
    let refused = stopped("I can't", "refusal").unwrap_err();
    assert_eq!(
        (refused.kind, refused.retryable),
        (ErrorKind::Refused, false)
    );
}

#[test]
fn an_id_the_api_refuses_is_mapped_alike_on_the_call_and_its_result() {
    let long = format!("call_1__thought__{}+/=", "A".repeat(200));
    let history = vec![
        json!({"role": "user", "content": "hi"}),
        json!({"role": "assistant", "tool_calls": [
            {"id": long, "type": "function", "function": {"name": "read", "arguments": "{}"}},
            {"id": "toolu_ok", "type": "function", "function": {"name": "read", "arguments": "{}"}}]}),
        json!({"role": "tool", "tool_call_id": long, "content": "one"}),
        json!({"role": "tool", "tool_call_id": "toolu_ok", "content": "two"}),
    ];
    let out = convert_messages(&history, true, true, &Default::default(), &HashSet::new());
    let sent = out[1]["content"][0]["id"].as_str().unwrap();
    assert_ne!(sent, long);
    assert!(sent.len() <= 64);
    assert!(
        sent.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    );
    assert_eq!(out[2]["content"][0]["tool_use_id"], sent);
    assert_eq!(out[1]["content"][1]["id"], "toolu_ok");
    assert_eq!(out[2]["content"][1]["tool_use_id"], "toolu_ok");
}

fn thinking_off_model(model: &str) -> ResolvedModel {
    ResolvedModel {
        alias: "m".into(),
        model: model.into(),
        display_name: None,
        protocol: crate::config::Protocol::Anthropic,
        base_url: "http://localhost".into(),
        api_key: String::new(),
        headers: Default::default(),
        tool_names: Default::default(),
        session_header: None,
        ca_file: None,
        max_output: None,
        context_window: None,
        capabilities: Default::default(),
        thinking: Thinking::Off,
        cache_control: false,
        plan: None,
    }
}

fn thinking_off_body(model: &str) -> Value {
    let model = thinking_off_model(model);
    let messages = vec![json!({"role": "user", "content": "hi"})];
    let prepared = prepare(&model, &messages, &[], &HashSet::new()).unwrap();
    serde_json::from_slice(&prepared.body).unwrap()
}

#[test]
fn disabled_thinking_is_left_out_where_the_model_refuses_it() {
    for model in [
        "claude-opus-5-5",
        "anthropic/claude-sonnet-5-5",
        "claude-fable-5-2",
        "claude-mythos-5",
    ] {
        assert!(
            thinking_off_body(model).get("thinking").is_none(),
            "`{model}` refuses `disabled`, so the field is left out"
        );
    }
    for model in [
        "claude-sonnet-4-5-20250929",
        "claude-opus-4-8",
        "claude-haiku-5-5",
        "claude-sonnet-5",
        "MiniMax-M3.1-Flash",
    ] {
        assert_eq!(
            thinking_off_body(model)["thinking"],
            json!({"type": "disabled"}),
            "`{model}` takes `disabled`"
        );
    }
    assert!(
        !ClaudeVersion::parse("claude-fable-5-1")
            .unwrap()
            .can_disable()
    );
    assert!(
        ClaudeVersion::parse("claude-opus-4-8")
            .unwrap()
            .can_disable()
    );
    assert!(
        ClaudeVersion::parse("claude-haiku-5-5")
            .unwrap()
            .can_disable()
    );
}

fn stored(reply: &Reply) -> Value {
    let mut message = json!({"role": "assistant"});
    if !reply.text.is_empty() || reply.tool_calls.is_empty() {
        message["content"] = reply.text.clone().into();
    }
    if !reply.reasoning_items.is_empty() {
        message["reasoning_items"] = reply.reasoning_items.clone().into();
    }
    if !reply.tool_calls.is_empty() {
        message["tool_calls"] = reply
            .tool_calls
            .iter()
            .map(|call| {
                json!({"id": call.id, "type": "function", "function": {"name": call.name, "arguments": call.arguments}})
            })
            .collect::<Vec<_>>()
            .into();
    }
    message
}

fn block_kinds(blocks: &[Value]) -> Vec<&str> {
    blocks
        .iter()
        .map(|block| block["type"].as_str().unwrap())
        .collect()
}

#[test]
fn a_streamed_interleaved_reply_replays_in_its_own_order() {
    let mut parser = Parser::default();
    let mut reply = Reply::default();
    let mut sink = |_: Delta| {};
    let events = [
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 1}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "plan"}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "s0"}}),
        json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Checking."}}),
        json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": "t1", "name": "read", "input": {}}}),
        json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "{\"path\":\"x\"}"}}),
        json!({"type": "content_block_start", "index": 3, "content_block": {"type": "thinking", "thinking": ""}}),
        json!({"type": "content_block_delta", "index": 3, "delta": {"type": "thinking_delta", "thinking": "again"}}),
        json!({"type": "content_block_delta", "index": 3, "delta": {"type": "signature_delta", "signature": "s1"}}),
        json!({"type": "content_block_start", "index": 4, "content_block": {"type": "tool_use", "id": "t2", "name": "read", "input": {}}}),
        json!({"type": "content_block_delta", "index": 4, "delta": {"type": "input_json_delta", "partial_json": "{\"path\":\"y\"}"}}),
        json!({"type": "content_block_start", "index": 5, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 5, "delta": {"type": "text_delta", "text": "It works!"}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}}),
        json!({"type": "message_stop"}),
    ];
    for event in &events {
        parser.event(event, &mut reply, &mut sink).unwrap();
    }
    parser.finish(&mut reply).unwrap();
    let message = stored(&reply);
    assert_eq!(
        message["reasoning_items"][0]["killi_blocks"],
        json!([
            "thinking", "text", "tool_use", "thinking", "tool_use", "text"
        ])
    );
    let history = vec![json!({"role": "user", "content": "go"}), message];
    let out = convert_messages(&history, true, false, &Default::default(), &HashSet::new());
    let blocks = out[1]["content"].as_array().unwrap();
    assert_eq!(
        block_kinds(blocks),
        [
            "thinking", "text", "tool_use", "thinking", "tool_use", "text"
        ],
        "{out:?}"
    );
    assert_eq!(blocks[1]["text"], "Checking.");
    assert_eq!(blocks[5]["text"], "It works!");
    assert!(
        blocks
            .iter()
            .all(|block| block.get("killi_blocks").is_none() && block.get("killi_texts").is_none()),
        "killi's own fields never reach the API: {out:?}"
    );
}

fn mixed_message() -> Value {
    json!({
        "role": "assistant",
        "content": "Checking.It works!",
        "reasoning_items": [
            {"type": "thinking", "thinking": "plan", "signature": "s0",
             "killi_blocks": ["thinking", "text", "tool_use", "thinking", "tool_use", "text"],
             "killi_texts": [9, 9]},
            {"type": "thinking", "thinking": "again", "signature": "s1"},
        ],
        "tool_calls": [
            {"id": "a", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"x\"}"}},
            {"id": "b", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"y\"}"}},
        ],
    })
}

#[test]
fn a_stored_mixed_message_replays_each_block_where_the_stream_delivered_it() {
    let message = mixed_message();
    let blocks = assistant_blocks(&message, true, &Default::default(), &HashSet::new());
    assert_eq!(
        block_kinds(&blocks),
        [
            "thinking", "text", "tool_use", "thinking", "tool_use", "text"
        ]
    );
    assert_eq!(blocks[1], json!({"type": "text", "text": "Checking."}));
    assert_eq!(blocks[3]["thinking"], "again");
    assert_eq!(blocks[5], json!({"type": "text", "text": "It works!"}));
    assert!(
        blocks
            .iter()
            .all(|block| block.get("killi_blocks").is_none())
    );
}

#[test]
fn a_signature_rejected_after_switching_to_claude_keeps_the_retry_order_on_the_next_turn() {
    let minimax = thinking_off_model("MiniMax-M3.1-Flash");
    let claude = thinking_off_model("claude-sonnet-4-6");
    let history = vec![
        json!({"role": "user", "content": "go"}),
        mixed_message(),
        json!({"role": "tool", "tool_call_id": "a", "content": "one"}),
        json!({"role": "tool", "tool_call_id": "b", "content": "two"}),
    ];
    let mut next = history.clone();
    next.push(json!({"role": "assistant", "content": "done"}));
    next.push(json!({"role": "user", "content": "continue"}));
    let original = prepare(&minimax, &history, &[], &HashSet::new()).unwrap();
    for (index, signature) in [(0, "s0"), (3, "s1")] {
        let mut retry = prepare(&claude, &history, &[], &HashSet::new()).unwrap();
        let error = format!("messages.1.content.{index}: Invalid `signature` in `thinking` block");
        let rejected = omit_rejected_thinking(&mut retry.body, &error).unwrap();
        assert_eq!(rejected, signature);
        let dropped = HashSet::from([rejected]);
        assert_eq!(
            prepare(&claude, &history, &[], &dropped).unwrap().body,
            retry.body
        );
        let retry: Value = serde_json::from_slice(&retry.body).unwrap();
        let turn = prepare(&claude, &next, &[], &dropped).unwrap();
        let turn: Value = serde_json::from_slice(&turn.body).unwrap();
        assert_eq!(turn["messages"][1], retry["messages"][1]);
        assert_eq!(
            prepare(&minimax, &history, &[], &dropped).unwrap().body,
            original.body
        );
    }
    assert_eq!(history[1], mixed_message());
}

#[test]
fn rejecting_a_thought_does_not_make_an_incomplete_order_valid() {
    let mut message = mixed_message();
    message["reasoning_items"][0]["killi_blocks"] =
        json!(["text", "tool_use", "thinking", "tool_use", "text"]);
    message["reasoning_items"][1] = json!({"type": "redacted_thinking", "data": "opaque"});
    let dropped = HashSet::from(["s0".to_string()]);
    let blocks = assistant_blocks(&message, true, &Default::default(), &dropped);
    assert_eq!(
        block_kinds(&blocks),
        ["redacted_thinking", "text", "tool_use", "tool_use"]
    );
    assert_eq!(blocks[1]["text"], "Checking.It works!");
}

#[test]
fn a_stored_reply_without_an_order_keeps_thinking_first() {
    let message = json!({
        "role": "assistant",
        "content": "answer",
        "reasoning_items": [
            {"type": "thinking", "thinking": "one", "signature": "s0"},
            {"type": "thinking", "thinking": "two", "signature": "s1"},
        ],
    });
    let blocks = assistant_blocks(&message, true, &Default::default(), &HashSet::new());
    assert_eq!(block_kinds(&blocks), ["thinking", "thinking", "text"]);
}

#[test]
fn a_rejected_signature_is_left_out_of_the_next_request() {
    let history = vec![
        json!({"role": "user", "content": "go"}),
        json!({
            "role": "assistant",
            "reasoning_items": [
                {"type": "thinking", "thinking": "bad", "signature": "s0"},
                {"type": "thinking", "thinking": "good", "signature": "s1"},
            ],
            "content": "ok",
        }),
    ];
    let kept = convert_messages(&history, true, false, &Default::default(), &HashSet::new());
    assert_eq!(kept[1]["content"].as_array().unwrap().len(), 3);
    let dropped = convert_messages(
        &history,
        true,
        false,
        &Default::default(),
        &HashSet::from(["s0".to_string()]),
    );
    let blocks = dropped[1]["content"].as_array().unwrap();
    assert!(
        blocks
            .iter()
            .all(|block| block.get("signature").and_then(|s| s.as_str()) != Some("s0")),
        "the rejected block is left out: {blocks:?}"
    );
    assert_eq!(blocks.len(), 2);
}

#[test]
fn the_prepared_body_is_the_same_every_time() {
    let model = ResolvedModel {
        alias: "m".into(),
        model: "gpt-test".into(),
        display_name: None,
        protocol: crate::config::Protocol::Anthropic,
        base_url: "http://localhost".into(),
        api_key: "k".into(),
        headers: Default::default(),
        tool_names: BTreeMap::from([("bash".to_string(), "run_command".to_string())]),
        session_header: None,
        ca_file: None,
        max_output: None,
        context_window: None,
        capabilities: Default::default(),
        thinking: Thinking::Off,
        cache_control: false,
        plan: None,
    };
    let messages = vec![
        json!({"role": "system", "content": "rules"}),
        json!({"role": "user", "content": [
            {"type": "text", "text": "look"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}},
        ]}),
        json!({"role": "assistant", "content": "on it", "tool_calls": [
            {"id": "c1", "type": "function", "function": {"name": "bash", "arguments": "{\"cmd\":\"ls\"}"}},
        ]}),
        json!({"role": "tool", "tool_call_id": "c1", "content": "out"}),
    ];
    let tools = vec![json!({"type": "function", "function": {
        "name": "bash", "description": "Run", "parameters": {"type": "object"},
    }})];
    let prepared = prepare(&model, &messages, &tools, &HashSet::new()).unwrap();
    let body: Value = serde_json::from_slice(&prepared.body).unwrap();
    assert_eq!(
        body,
        json!({
            "model": "gpt-test",
            "max_tokens": 64000,
            "stream": true,
            "system": [{"type": "text", "text": "rules", "cache_control": {"type": "ephemeral"}}],
            "tools": [{"name": "run_command", "description": "Run",
                       "input_schema": {"type": "object"},
                       "cache_control": {"type": "ephemeral"}}],
            "messages": [
                {"role": "user", "content": [
                    {"type": "text", "text": "look"},
                    {"type": "text", "text": "[image omitted: this model can't see images]"},
                ]},
                {"role": "assistant", "content": [
                    {"type": "text", "text": "on it"},
                    {"type": "tool_use", "id": "c1", "name": "run_command", "input": {"cmd": "ls"}},
                ]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "c1", "content": "out",
                     "cache_control": {"type": "ephemeral"}},
                ]},
            ],
            "thinking": {"type": "disabled"},
        })
    );
}
