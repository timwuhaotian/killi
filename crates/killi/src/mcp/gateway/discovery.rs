use super::*;

const PAGE_BYTES: usize = 8 * 1024;
const SUMMARY_BYTES: usize = 120;

impl Mcp {
    pub(super) async fn discover(&self, server: &str, args: &Value) -> Output {
        let invocation = args.get("tool").is_some() || args.get("arguments").is_some();
        let result = if let Some(schema) = args.get("schema") {
            if invocation || args.get("offset").is_some() {
                return Output::error(
                    "For lookup only, send `server` and `schema` without `tool`, `arguments` or `offset`.",
                );
            }
            let Some(name) = schema.as_str().filter(|name| !name.trim().is_empty()) else {
                return Output::error("mcp `schema` needs a nonempty tool name string.");
            };
            self.with_tools(server, |tools| match named(tools, name) {
                Some(tool) => Output::ok(details(tool)).brief(format!("{server}/{name} schema")),
                None => Output::error(format!(
                    "No tool `{name}` on MCP server `{server}`. Use `server` alone to list tools."
                )),
            })
            .await
        } else {
            let offset = match args.get("offset") {
                None => 0,
                Some(_) if invocation => {
                    return Output::error(
                        "Use `offset` with `server` alone to continue a listing.",
                    );
                }
                Some(_) => {
                    let Some(offset) =
                        crate::tools::uint(args, "offset").and_then(|n| usize::try_from(n).ok())
                    else {
                        return Output::error("mcp `offset` needs a nonnegative integer.");
                    };
                    offset
                }
            };
            self.with_tools(server, |tools| listing(server, tools, offset))
                .await
        };
        result.unwrap_or_else(|e| {
            Output::error(format!("Could not reach MCP server {server}: {e:#}"))
        })
    }
}

pub(super) fn named<'a>(tools: &'a [Value], name: &str) -> Option<&'a Value> {
    tools
        .iter()
        .find(|tool| tool["name"].as_str() == Some(name))
}

fn description(tool: &Value) -> &str {
    tool["description"].as_str().unwrap_or_default().trim()
}

fn details(tool: &Value) -> String {
    let name = tool["name"].as_str().unwrap_or_default();
    let schema = tool
        .get("inputSchema")
        .map(Value::to_string)
        .unwrap_or_else(|| "{}".into());
    let mut description = description(tool);
    if description.len() + schema.len() > crate::tools::MAX_BYTES {
        description = crate::llm::truncate(description, SUMMARY_BYTES);
    }
    format!("\n## {name}\n{description}\nArguments: {schema}\n")
}

fn listing(server: &str, tools: &[Value], offset: usize) -> Output {
    if offset > 0 {
        if offset >= tools.len() {
            return Output::error(format!(
                "`offset` {offset} is outside the listing of {} tools.",
                tools.len()
            ));
        }
        return page(server, tools, offset);
    }
    let mut text = format!("Tools on {server}:\n");
    for tool in tools {
        if text.len() + description(tool).len() > PAGE_BYTES {
            return page(server, tools, 0);
        }
        let entry = details(tool);
        if text.len() + entry.len() > PAGE_BYTES {
            return page(server, tools, 0);
        }
        text.push_str(&entry);
    }
    Output::ok(text).brief(format!("{} tools", tools.len()))
}

fn page(server: &str, tools: &[Value], offset: usize) -> Output {
    let total = tools.len();
    let mut text = format!(
        "Tools on {server} ({total} total). Use `server` and `schema` with an exact tool name for its arguments.\n"
    );
    let next = |index| format!("Next: {}", json!({"server": server, "offset": index}));
    let reserve = next(total).len();
    for (index, tool) in tools.iter().enumerate().skip(offset) {
        let name = tool["name"].as_str().unwrap_or_default();
        let description = description(tool);
        let summary = crate::llm::truncate(
            description.lines().next().unwrap_or_default(),
            SUMMARY_BYTES,
        );
        let ellipsis = if summary.len() < description.len() {
            "…"
        } else {
            ""
        };
        let line = format!("- {name} {summary}{ellipsis}\n");
        if text.len() + line.len() + reserve > PAGE_BYTES {
            if index == offset {
                return Output::error(
                    "MCP server or tool name is too long to fit on a listing page.",
                );
            }
            text.push_str(&next(index));
            break;
        }
        text.push_str(&line);
    }
    Output::ok(text).brief(format!("{total} tools"))
}
