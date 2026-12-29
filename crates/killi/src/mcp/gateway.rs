mod discovery;

use super::*;

use super::connection::RpcError;
use crate::tools::Output;

const EAGER_TIMEOUT: Duration = Duration::from_secs(30);

impl Mcp {
    fn refused(&self, server: &str) -> Option<Output> {
        self.off
            .borrow()
            .contains(server)
            .then(|| Output::error(format!("The user turned off the MCP server `{server}` with /mcp. Don't use it unless they turn it on again.")))
    }

    pub fn definition(&self) -> Option<Value> {
        if self.servers.is_empty() {
            return None;
        }
        let names = match self.names().join(", ") {
            names if names.is_empty() => "none are on now".to_string(),
            names => names,
        };
        Some(json!({"type": "function", "function": {
            "name": crate::tools::route::MCP,
            "description": format!("MCP servers: {names}. Use `server` alone to list tools, add `schema` to inspect one by exact name, or `tool` and `arguments` to run it."),
            "parameters": {"type": "object", "properties": {
                "server": {"type": "string"},
                "schema": {"type": "string", "description": "Exact tool name for lookup only. Omit `tool` and `arguments`."},
                "offset": {"type": "integer", "minimum": 0, "description": "Continue a large listing at the returned zero-based offset."},
                "tool": {"type": "string"},
                "arguments": {"type": "object", "description": "The tool's arguments as a JSON object, exactly as its `Arguments:` schema shows."}
            }, "required": ["server"]}
        }}))
    }

    pub async fn start_eager(&mut self, names: &[String]) -> (Vec<Value>, Vec<String>) {
        self.start_eager_within(names, EAGER_TIMEOUT).await
    }

    pub(super) async fn start_eager_within(
        &mut self,
        names: &[String],
        limit: Duration,
    ) -> (Vec<Value>, Vec<String>) {
        let mut definitions = Vec::new();
        let mut problems = Vec::new();
        let started = futures_util::future::join_all(names.iter().map(|name| {
            let tools = tokio::time::timeout(limit, self.tools(name));
            async move {
                let tools = tools
                    .await
                    .unwrap_or_else(|_| Err(anyhow!("didn't start within {}s", limit.as_secs())));
                (name, tools)
            }
        }))
        .await;
        for (name, tools) in started {
            match tools {
                Ok(tools) => {
                    for tool in tools {
                        let tool_name = tool["name"].as_str().unwrap_or_default();
                        let native = crate::tools::route::native_name(name, tool_name);
                        self.native
                            .insert(native.clone(), (name.clone(), tool_name.to_string()));
                        definitions.push(json!({"type": "function", "function": {
                            "name": native,
                            "description": tool["description"].as_str().unwrap_or_default(),
                            "parameters": tool.get("inputSchema").cloned().unwrap_or_else(|| json!({"type": "object"})),
                        }}));
                    }
                }
                Err(e) => problems.push(format!("MCP server {name}: {e:#}")),
            }
        }
        (definitions, problems)
    }

    pub fn is_native(&self, name: &str) -> bool {
        self.native.contains_key(name)
    }

    pub async fn call_native(&self, name: &str, arguments: Value, images: bool) -> Output {
        let Some((server, tool)) = self.native.get(name) else {
            return Output::error(format!("Unknown tool `{name}`."));
        };
        if let Some(refused) = self.refused(server) {
            return refused;
        }
        self.call(server, tool, arguments, images).await
    }

    pub async fn run(&self, args: &Value, images: bool) -> Output {
        let Some(server) = args["server"].as_str() else {
            return Output::error("mcp needs `server`.");
        };
        if !self.servers.contains_key(server) {
            return Output::error(format!(
                "No MCP server `{server}`. Servers: {}.",
                self.names().join(", ")
            ));
        }
        if let Some(refused) = self.refused(server) {
            return refused;
        }
        if args.get("schema").is_none()
            && args.get("offset").is_none()
            && let Some(tool) = args["tool"].as_str().filter(|t| !t.is_empty())
        {
            return match self.tool_arguments(server, tool, args).await {
                Ok(arguments) => self.call(server, tool, arguments, images).await,
                Err(refused) => refused,
            };
        }
        self.discover(server, args).await
    }

    async fn shape(&self, server: &str, tool: &str) -> Shape {
        self.with_tools(server, |tools| {
            Shape::of(discovery::named(tools, tool).and_then(|t| t.get("inputSchema")))
        })
        .await
        .unwrap_or_else(|_| Shape::of(None))
    }

    async fn tool_arguments(
        &self,
        server: &str,
        tool: &str,
        args: &Value,
    ) -> Result<Value, Output> {
        let sent = match Self::sent_arguments(args) {
            Ok(sent) => sent,
            Err(problem) => {
                return Err(Output::error(format!(
                    "{problem}\n{}",
                    self.shape(server, tool).await.text
                )));
            }
        };
        if let Some(arguments) = sent {
            return Ok(arguments);
        }
        let shape = self.shape(server, tool).await;
        if shape.required.is_empty() {
            return Ok(json!({}));
        }
        Err(Output::error(format!(
            "mcp needs `arguments` for {tool}:\n{}",
            shape.text
        )))
    }

    pub(super) fn sent_arguments(args: &Value) -> Result<Option<Value>, String> {
        match args.get("arguments") {
            Some(value @ Value::Object(_)) => Ok(Some(value.clone())),
            Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
            Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
                Ok(parsed @ Value::Object(_)) => Ok(Some(parsed)),
                Ok(_) => {
                    Err("mcp `arguments` is a string but not a JSON object; send an object.".into())
                }
                Err(e) => Err(format!("mcp `arguments` is a string but not JSON: {e}")),
            },
            _ => Ok(None),
        }
    }

    pub(super) async fn tools(&self, server: &str) -> Result<Vec<Value>> {
        self.with_tools(server, <[Value]>::to_vec).await
    }

    async fn with_tools<T>(&self, server: &str, inspect: impl FnOnce(&[Value]) -> T) -> Result<T> {
        if let Some(tools) = self.listed.borrow().get(server) {
            return Ok(inspect(tools));
        }
        let connection = self.connection(server).await?;
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let mut result = connection.request("tools/list", params).await?;
            if let Some(page) = result.get_mut("tools").and_then(Value::as_array_mut) {
                tools.append(page);
            }
            match result["nextCursor"].as_str() {
                Some(next) if !next.is_empty() => cursor = Some(next.to_string()),
                _ => break,
            }
        }
        let output = inspect(&tools);
        self.listed.borrow_mut().insert(server.to_string(), tools);
        Ok(output)
    }

    async fn call(&self, server: &str, tool: &str, arguments: Value, images: bool) -> Output {
        let connection = match self.connection(server).await {
            Ok(connection) => connection,
            Err(e) => return Output::error(format!("Could not reach MCP server {server}: {e:#}")),
        };
        let result = match connection
            .request("tools/call", json!({"name": tool, "arguments": arguments}))
            .await
        {
            Ok(result) => result,

            Err(e) => {
                let mut text = format!("{server}/{tool} failed: {e:#}");
                if e.downcast_ref::<RpcError>()
                    .is_some_and(|error| error.code == Some(-32602))
                {
                    text.push_str(&format!("\n{}", self.shape(server, tool).await.text));
                }
                return Output::error(text);
            }
        };
        let empty = Vec::new();
        let content = result["content"].as_array().unwrap_or(&empty);
        let (mut text, image) = Self::render_parts(content, images);
        if text.is_empty()
            && let Some(structured) = result.get("structuredContent")
        {
            text.push(structured.to_string());
        }
        let body = if text.is_empty() {
            "(no content)".to_string()
        } else {
            text.join("\n")
        };
        let mut output = if result["isError"] == true {
            Output::error(body)
        } else {
            Output::ok(body).brief(format!("{server}/{tool}"))
        };
        output.image = image;
        output
    }

    pub(super) fn render_parts(content: &[Value], images: bool) -> (Vec<String>, Option<String>) {
        let mut text = Vec::new();
        let mut image = None;
        for part in content {
            match part["type"].as_str() {
                Some("text") => text.push(part["text"].as_str().unwrap_or_default().to_string()),
                Some("image") if images && image.is_none() => {
                    image = Some(format!(
                        "data:{};base64,{}",
                        part["mimeType"].as_str().unwrap_or("image/png"),
                        part["data"].as_str().unwrap_or_default()
                    ));
                    text.push("(image attached below)".into());
                }
                Some("image") => text.push(image_note(part)),
                Some("resource") => text.push(
                    part["resource"]["text"]
                        .as_str()
                        .map_or_else(|| part["resource"].to_string(), String::from),
                ),
                _ => text.push(part.to_string()),
            }
        }
        (text, image)
    }
}

struct Shape {
    text: String,

    required: Vec<String>,
}

impl Shape {
    fn of(schema: Option<&Value>) -> Self {
        let is_required = |property: &str| {
            schema
                .and_then(|s| s["required"].as_array())
                .is_some_and(|list| list.iter().any(|v| v.as_str() == Some(property)))
        };
        let Some(properties) = schema.and_then(|s| s["properties"].as_object()) else {
            return Self {
                text: format!(
                    "its schema names no arguments ({}); send `arguments` as an object.",
                    crate::llm::truncate(
                        &schema.map_or_else(|| "{}".into(), Value::to_string),
                        300
                    )
                ),
                required: Vec::new(),
            };
        };
        let required: Vec<String> = properties
            .keys()
            .filter(|property| is_required(property))
            .cloned()
            .collect();
        let optional: Vec<String> = properties
            .keys()
            .filter(|property| !is_required(property))
            .cloned()
            .collect();

        let takes: Vec<String> = required
            .iter()
            .chain(optional.iter())
            .map(|property| {
                format!(
                    "{property} ({}{})",
                    kind(&properties[property]),
                    if required.contains(property) {
                        ", required"
                    } else {
                        ""
                    }
                )
            })
            .collect();

        let example: Vec<String> = if required.is_empty() {
            optional
        } else {
            required.clone()
        }
        .iter()
        .map(|property| format!("\"{property}\": \"<{}>\"", kind(&properties[property])))
        .collect();
        Self {
            text: format!(
                "{}. Send `arguments` as a JSON object, e.g. {{{}}}.",
                takes.join(", "),
                example.join(", ")
            ),
            required,
        }
    }
}

fn kind(property: &Value) -> &str {
    property["type"].as_str().unwrap_or("value")
}

fn image_note(part: &Value) -> String {
    let mime = part["mimeType"].as_str().unwrap_or("image/png");
    let kb = part["data"]
        .as_str()
        .map_or(0, |data| data.len() * 3 / 4 / 1024);
    format!("[image omitted: {mime} ({kb} KB not shown)]")
}
