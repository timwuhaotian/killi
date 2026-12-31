use super::*;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn scratch(name: &str) -> crate::test_temp::TempDir {
    crate::test_temp::TempDir::new(&format!("killi-copilot-{name}"))
}

fn signed_in_until(expires_at: u64) -> Credentials {
    Credentials {
        access_token: "old-copilot".into(),
        refresh_token: "ghu_github".into(),
        expires_at,
    }
}

async fn exchange_server(
    replies: Vec<(u16, String)>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let url = format!(
        "http://127.0.0.1:{}/copilot_internal/v2/token",
        listener.local_addr().unwrap().port()
    );
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    tokio::spawn(async move {
        for (status, reply) in replies {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let read = stream.read(&mut chunk).await.unwrap();
                request.extend_from_slice(&chunk[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            seen.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&request).into_owned());
            let response = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (url, requests)
}

#[test]
fn the_catalog_lists_usable_models_on_their_endpoints() {
    let catalog = serde_json::json!({"data": [
        {
            "id": "claude-sonnet-5", "name": "Claude Sonnet 5", "model_picker_enabled": true,
            "supported_endpoints": ["/v1/messages"],
            "capabilities": {
                "limits": {
                    "max_context_window_tokens": 1000000, "max_output_tokens": 64000,
                    "vision": {"supported_media_types": ["image/png"]}
                },
                "supports": {
                    "tool_calls": true, "vision": true,
                    "reasoning_effort": ["low", "medium", "high"]
                }
            }
        },
        {
            "id": "gpt-5.4", "model_picker_enabled": true,
            "supported_endpoints": ["/responses"],
            "capabilities": {
                "limits": {"max_context_window_tokens": 400000, "max_output_tokens": 128000},
                "supports": {"tool_calls": true, "reasoning_effort": ["none", "low", "high"]}
            }
        },
        {
            "id": "gpt-4o", "model_picker_enabled": true,
            "supported_endpoints": ["/chat/completions"],
            "capabilities": {"limits": {"max_context_window_tokens": 128000}, "supports": {"tool_calls": true}}
        },
        {
            "id": "gemini-2.5-pro", "model_picker_enabled": true,
            "supported_endpoints": ["/chat/completions"],
            "capabilities": {"limits": {"max_context_window_tokens": 100000}, "supports": {"tool_calls": true}}
        },
        {
            "id": "disabled", "model_picker_enabled": true, "policy": {"state": "disabled"},
            "supported_endpoints": ["/chat/completions"]
        },
        {
            "id": "hidden", "model_picker_enabled": false,
            "supported_endpoints": ["/chat/completions"]
        },
        {"id": "embeddings-only", "supported_endpoints": ["/embeddings"]},
        {"id": "claude-opus-4.6"}
    ]});
    let models = models_from(&catalog);
    assert_eq!(
        models
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        [
            "claude-sonnet-5",
            "gpt-5.4",
            "gpt-4o",
            "gemini-2.5-pro",
            "claude-opus-4.6"
        ]
    );
    assert_eq!(models[0].protocol, Some("anthropic"));
    assert_eq!(
        (
            models[0].context,
            models[0].output,
            models[0].images,
            models[0].thinking,
            models[0].tools
        ),
        (Some(1000000), Some(64000), true, true, true)
    );
    assert_eq!(models[0].efforts, ["low", "medium", "high"]);
    assert_eq!(models[1].protocol, Some("openai_responses"));
    assert_eq!(
        models[1].efforts,
        ["low", "high"],
        "none is not a thinking level"
    );
    assert_eq!(models[2].protocol, Some("openai"));
    assert!(!models[2].thinking);
    assert_eq!(models[3].protocol, Some("openai"));
    assert_eq!(
        models[4].protocol,
        Some("anthropic"),
        "a model without endpoints falls back to its family"
    );
    assert!(models[4].tools && !models[4].thinking);
}

#[test]
fn headers_carry_the_editor_identity_and_interaction() {
    let user: std::collections::BTreeMap<_, _> = headers(false, false).into_iter().collect();
    assert_eq!(user["user-agent"], "GitHubCopilotChat/0.35.0");
    assert_eq!(user["editor-version"], EDITOR_VERSION);
    assert_eq!(user["editor-plugin-version"], EDITOR_PLUGIN_VERSION);
    assert_eq!(user["copilot-integration-id"], "vscode-chat");
    assert_eq!(user["x-github-api-version"], "2026-08-01");
    assert_eq!(user["openai-intent"], "conversation-edits");
    assert_eq!(user["x-initiator"], "user");
    assert!(!user.contains_key("copilot-vision-request"));

    let agent: std::collections::BTreeMap<_, _> = headers(true, true).into_iter().collect();
    assert_eq!(agent["x-initiator"], "agent");
    assert_eq!(agent["copilot-vision-request"], "true");
}

#[test]
fn a_token_response_without_a_token_is_an_error() {
    let mut credentials = Credentials::default();
    assert!(credentials.take_tokens(&serde_json::json!({}), 1000).is_err());
    credentials
        .take_tokens(
            &serde_json::json!({"token": "tid=1", "expires_at": 2000}),
            1000,
        )
        .unwrap();
    assert_eq!(
        (credentials.access_token.as_str(), credentials.expires_at),
        ("tid=1", 2000)
    );
    credentials
        .take_tokens(&serde_json::json!({"token": "tid=2"}), 1000)
        .unwrap();
    assert_eq!(credentials.expires_at, 1000 + ASSUMED_LIFETIME);
}

#[tokio::test(flavor = "current_thread")]
async fn a_fresh_token_is_sent_and_an_expiring_or_rejected_one_is_exchanged() {
    let tmp = scratch("rotate");
    let path = tmp.join("copilot.json");
    let http = reqwest::Client::new();
    signed_in_until(now() + 3600).save(&path).unwrap();
    assert_eq!(
        access_token_at(&http, &path, "http://127.0.0.1:9/unreachable", None)
            .await
            .unwrap(),
        "old-copilot"
    );
    let expires = now() + 3600;
    let (url, requests) = exchange_server(vec![
        (
            200,
            format!(r#"{{"token":"tid=new","expires_at":{expires}}}"#),
        ),
        (
            200,
            format!(r#"{{"token":"tid=newer","expires_at":{expires}}}"#),
        ),
    ])
    .await;
    assert_eq!(
        access_token_at(&http, &path, &url, Some("old-copilot"))
            .await
            .unwrap(),
        "tid=new",
        "a rejected token is exchanged though it hasn't expired"
    );
    let saved = Credentials::load(&path).unwrap().unwrap();
    assert_eq!(
        (saved.access_token.as_str(), saved.refresh_token.as_str()),
        ("tid=new", "ghu_github")
    );
    let request = requests.lock().unwrap()[0].to_ascii_lowercase();
    for field in [
        "authorization: bearer ghu_github",
        "editor-version: vscode/",
        "editor-plugin-version: copilot-chat/",
        "copilot-integration-id: vscode-chat",
    ] {
        assert!(
            request.contains(field),
            "missing {field} in {request}"
        );
    }
    signed_in_until(now() + 60).save(&path).unwrap();
    assert_eq!(
        access_token_at(&http, &path, &url, None).await.unwrap(),
        "tid=newer"
    );
    assert_eq!(
        Credentials::load(&path).unwrap().unwrap().refresh_token,
        "ghu_github",
        "the GitHub token is kept across exchanges"
    );
    #[cfg(unix)]
    assert_eq!(
        std::fs::metadata(&path)
            .map(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o777)
            .unwrap(),
        0o600
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_revoked_sign_in_signs_out_but_a_refusal_or_outage_keeps_it() {
    let tmp = scratch("refusals");
    let path = tmp.join("copilot.json");
    let http = reqwest::Client::new();
    let (url, _) = exchange_server(vec![
        (503, "{}".into()),
        (401, r#"{"message":"Bad credentials"}"#.into()),
        (403, "{}".into()),
    ])
    .await;
    signed_in_until(0).save(&path).unwrap();
    assert!(matches!(
        access_token_at(&http, &path, &url, None).await,
        Err(TokenError::Transient(_))
    ));
    assert!(
        Credentials::load(&path).unwrap().unwrap().signed_in(),
        "a server error keeps the sign-in"
    );
    let Err(TokenError::SignIn(message)) = access_token_at(&http, &path, &url, None).await else {
        panic!("a 401 ends the sign-in");
    };
    assert!(message.contains("killi login copilot"), "{message}");
    assert!(!Credentials::load(&path).unwrap().unwrap().signed_in());
    signed_in_until(0).save(&path).unwrap();
    let Err(TokenError::SignIn(message)) = access_token_at(&http, &path, &url, None).await else {
        panic!("a 403 is a plan refusal");
    };
    assert!(message.contains(PLANS_URL), "{message}");
    assert!(
        Credentials::load(&path).unwrap().unwrap().signed_in(),
        "a 403 keeps the GitHub token"
    );
}

#[test]
fn entitlement_and_endpoint_answers_are_read_from_github() {
    assert_eq!(
        endpoints_api(&serde_json::json!({"endpoints": {"api": "https://api.business.githubcopilot.com/"}})),
        Some("https://api.business.githubcopilot.com".into())
    );
    assert_eq!(endpoints_api(&serde_json::json!({})), None);
    assert_eq!(entitlement_error(&serde_json::json!({})), None);
    assert_eq!(
        entitlement_error(&serde_json::json!({"chat_enabled": true})),
        None
    );
    let signup = entitlement_error(
        &serde_json::json!({"chat_enabled": false, "can_signup_for_limited": true}),
    )
    .unwrap();
    assert!(signup.contains(PLANS_URL), "{signup}");
    let no_access = entitlement_error(&serde_json::json!({"chat_enabled": false})).unwrap();
    assert!(no_access.contains(PLANS_URL), "{no_access}");
}

#[test]
fn advice_names_the_way_out() {
    assert!(
        advice("HTTP 429 Too Many Requests: {}").contains(USAGE_URL),
        "rate limits point at usage"
    );
    assert!(advice("HTTP 402 Payment Required: {}").contains(USAGE_URL));
    assert!(advice("HTTP 401 Unauthorized: {}").contains("killi login copilot"));
    assert!(advice("HTTP 403 Forbidden: {}").contains(PLANS_URL));
    assert_eq!(advice("HTTP 400 Bad Request: {}"), "");
}

#[tokio::test(flavor = "current_thread")]
async fn the_device_flow_waits_out_pending_and_slow_down_then_takes_the_token() {
    let (url, bodies) = crate::login::chatgpt::tests::token_server(vec![
        (
            200,
            r#"{"device_code":"dev-1","user_code":"ABCD-1234","verification_uri":"https://github.com/login/device","expires_in":900,"interval":1}"#,
        ),
        (200, r#"{"error":"authorization_pending"}"#),
        (200, r#"{"error":"slow_down","interval":1}"#),
        (200, r#"{"access_token":"ghu_123","token_type":"bearer"}"#),
    ])
    .await;
    let http = reqwest::Client::new();
    let device = request_device(&http, &url).await.unwrap();
    assert_eq!(device.user_code, "ABCD-1234");
    let token = poll(&http, &url, &device, Duration::from_millis(1))
        .await
        .unwrap();
    assert_eq!(token["access_token"], "ghu_123");
    let bodies = bodies.lock().unwrap();
    assert!(
        bodies[0].contains("client_id=Iv1.b507a08c87ecfe98") && bodies[0].contains("scope=read%3Auser"),
        "{}",
        bodies[0]
    );
    for poll in &bodies[1..] {
        assert!(
            poll.contains("device_code=dev-1") && poll.contains("grant_type=urn%3Aietf"),
            "{poll}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_declined_or_expired_code_ends_the_sign_in() {
    let http = reqwest::Client::new();
    let device = Device {
        device_code: "dev-1".into(),
        user_code: "ABCD-1234".into(),
        verification_uri: "https://github.com/login/device".into(),
        verification_uri_complete: None,
        expires_in: Some(600),
        interval: Some(1),
    };
    for (body, expected) in [
        (r#"{"error":"access_denied"}"#, "declined"),
        (r#"{"error":"expired_token"}"#, "expired"),
    ] {
        let (url, _) = crate::login::chatgpt::tests::token_server(vec![(200, body)]).await;
        let error = poll(&http, &url, &device, Duration::from_millis(1))
            .await
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
    let mut short = device;
    short.expires_in = Some(1);
    short.interval = Some(2);
    let (url, _) = crate::login::chatgpt::tests::token_server(vec![]).await;
    let error = poll(&http, &url, &short, Duration::from_millis(1))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("expired"), "{error}");
}
