use super::*;

const CATALOG: &str = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) result='{}' ;;
    *'"tools/list"'*)
      printf '%s\n' "$line" >> lists
      case "$line" in
        *'"cursor":"more"'*) result=$(cat more) ;;
        *) result=$(cat first) ;;
      esac ;;
    *'"tools/call"'*) printf '%s\n' "$line" >> calls; result='{"content":[{"type":"text","text":"called"}]}' ;;
    *) continue ;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done"#;

fn catalog(dir: &Path, tools: &[Value]) -> Mcp {
    let (first, more) = tools.split_at(tools.len() / 2);
    std::fs::write(
        dir.join("first"),
        json!({"tools": first, "nextCursor": "more"}).to_string(),
    )
    .unwrap();
    std::fs::write(dir.join("more"), json!({"tools": more}).to_string()).unwrap();
    bash_server("t", CATALOG, 5_000, dir)
}

#[tokio::test(flavor = "current_thread")]
async fn exact_schema_is_lookup_only_and_the_small_listing_keeps_its_arguments() {
    let dir = crate::test_temp::TempDir::new("killi-mcp-schema");
    let schema =
        json!({"type":"object", "properties":{"kind":{"enum":["a", "b"]}}, "required":["kind"]});
    let mcp = catalog(
        &dir,
        &[
            json!({"name":"echo_all", "description":"All"}),
            json!({"name":"echo", "description":"One", "inputSchema": schema}),
        ],
    );
    let definition = mcp.definition().unwrap();
    let lookup = json!({"server":"t", "schema":"echo"});
    let result = mcp.run(&lookup, false).await;
    assert!(!result.is_error, "{}", result.text);
    assert!(
        result
            .text
            .contains(&format!("## echo\nOne\nArguments: {schema}"))
    );
    assert!(!result.text.contains("echo_all"));
    let list = mcp.run(&json!({"server":"t"}), false).await;
    assert_eq!(
        list.text,
        format!(
            "Tools on t:\n\n## echo_all\nAll\nArguments: {{}}\n\n## echo\nOne\nArguments: {schema}\n"
        )
    );
    assert_eq!(mcp.definition().unwrap(), definition);
    assert_eq!(
        definition["function"]["parameters"]["properties"]["schema"]["type"],
        "string"
    );
    let unknown = mcp
        .run(&json!({"server":"t", "schema":"Echo"}), false)
        .await;
    assert!(unknown.is_error && unknown.text.contains("Echo"));
    for invalid in [
        json!({"server":"t", "schema":"echo", "tool":"echo_all"}),
        json!({"server":"t", "schema":"echo", "arguments":{}}),
        json!({"server":"t", "schema":"echo", "tool":"echo", "arguments":{"kind":"a"}}),
        json!({"server":"t", "schema":null, "tool":"echo_all"}),
        json!({"server":"t", "schema":42, "tool":"echo_all"}),
        json!({"server":"t", "schema":"", "tool":"echo_all"}),
        json!({"server":"t", "schema":"  "}),
    ] {
        let refused = mcp.run(&invalid, false).await;
        assert!(
            refused.is_error && refused.text.contains("schema"),
            "{invalid}: {}",
            refused.text
        );
    }
    assert!(!mcp.toggle("t").unwrap());
    let off = mcp.run(&lookup, false).await;
    assert!(off.is_error && off.text.contains("turned off"));
    assert_eq!(
        std::fs::read_to_string(dir.join("lists"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    assert!(!dir.join("calls").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn one_oversized_entry_switches_to_summaries_without_burying_its_arguments() {
    let dir = crate::test_temp::TempDir::new("killi-mcp-oversized");
    let schema = json!({"type":"object", "properties":{"key":{"description":"X".repeat(9000)}}});
    let mcp = catalog(
        &dir,
        &[
            json!({"name":"large_schema", "description":"Long schema", "inputSchema":schema}),
            json!({"name":"large_description", "description":"字".repeat(30_000), "inputSchema":{"required":["name"]}}),
        ],
    );
    let list = mcp.run(&json!({"server":"t"}), false).await;
    assert!(list.text.len() <= 8192);
    assert!(list.text.contains("large_schema") && list.text.contains("large_description"));
    assert!(!list.text.contains("Arguments:") && !list.text.contains("Next:"));
    let large = mcp
        .run(&json!({"server":"t", "schema":"large_schema"}), false)
        .await;
    assert!(large.text.contains(&format!("Arguments: {schema}")));
    let verbose = mcp
        .run(&json!({"server":"t", "schema":"large_description"}), false)
        .await;
    assert!(verbose.text.len() <= crate::tools::MAX_BYTES);
    assert!(verbose.text.contains(r#"Arguments: {"required":["name"]}"#));
    assert!(!dir.join("calls").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn large_catalog_pages_reach_every_name_and_lookup_finds_the_middle_schema() {
    let dir = crate::test_temp::TempDir::new("killi-mcp-pages");
    let tools: Vec<_> = (0..301)
        .map(|i| {
            json!({
                "name": format!("item_{i:03}"),
                "description": format!("Action {i} {}\nLater detail", "字".repeat(100)),
                "inputSchema": {"type":"object", "properties": {"key":{"const":i}}},
            })
        })
        .collect();
    let mcp = catalog(&dir, &tools);
    let definition = mcp.definition().unwrap();
    assert_eq!(
        definition["function"]["parameters"]["properties"]["offset"]["type"],
        "integer"
    );
    let mut args = json!({"server":"t"});
    let mut names = Vec::new();
    let mut pages = 0;
    loop {
        let page = mcp.run(&args, false).await;
        assert!(!page.is_error, "{}", page.text);
        assert!(page.text.len() <= 8192);
        assert!(page.text.contains("`schema`") && page.text.contains("Action"));
        assert!(!page.text.contains("Arguments:") && !page.text.contains("Later detail"));
        let before = names.len();
        names.extend(page.text.lines().filter_map(|line| {
            line.strip_prefix("- ")?
                .split_whitespace()
                .next()
                .map(String::from)
        }));
        assert!(names.len() > before && names.len() <= tools.len());
        pages += 1;
        let Some(next) = page.text.lines().last().unwrap().strip_prefix("Next: ") else {
            break;
        };
        args = serde_json::from_str(next).unwrap();
        assert_eq!(args, json!({"server":"t", "offset":names.len()}));
    }
    assert!(pages >= 3);
    assert_eq!(
        names,
        (0..301).map(|i| format!("item_{i:03}")).collect::<Vec<_>>()
    );
    let result = mcp
        .run(&json!({"server":"t", "schema":"item_150"}), false)
        .await;
    assert!(!result.is_error && result.text.contains("Later detail"));
    assert!(
        result
            .text
            .contains(&format!("Arguments: {}", tools[150]["inputSchema"]))
    );
    assert!(!result.text.contains("item_151"));
    for invalid in [
        json!({"server":"t", "offset": -1}),
        json!({"server":"t", "offset": 301}),
        json!({"server":"t", "offset": 5, "schema":"item_150"}),
        json!({"server":"t", "offset": 5, "tool":"item_150"}),
    ] {
        assert!(mcp.run(&invalid, false).await.is_error, "{invalid}");
    }
    assert_eq!(mcp.definition().unwrap(), definition);
    assert_eq!(
        std::fs::read_to_string(dir.join("lists"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    assert!(!dir.join("calls").exists());
    let called = mcp
        .run(
            &json!({"server":"t", "tool":"item_150", "arguments":{"key":150}}),
            false,
        )
        .await;
    assert_eq!(called.text, "called");
    let sent: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("calls")).unwrap()).unwrap();
    assert_eq!(
        sent["params"],
        json!({"name":"item_150", "arguments":{"key":150}})
    );
}
