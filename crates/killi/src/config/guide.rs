use super::*;
use std::fs;
use std::io::{IsTerminal, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use anyhow::{Context, Result, bail};

pub(super) fn template() -> String {
    let (swarm_parallel, subagent_timeout, max_steps) = (
        super::DEFAULT_SWARM_PARALLEL,
        super::DEFAULT_SUBAGENT_TIMEOUT_MINUTES,
        super::DEFAULT_MAX_STEPS,
    );
    format!(
        r#"# killi's config. Models are named "<provider>/<model>". Add one from inside a session
# with /provider, or copy another agent's setup with `killi import`; /model picks one.
#
# To write one by hand, uncomment a block below and set default_model.
#
# default_model = "openai/gpt-5.5"
#
# [providers.openai]
# type = "openai"                 # OpenAI chat completions, and compatible APIs
# base_url = "https://api.openai.com/v1"
# api_key_env = "OPENAI_API_KEY"  # or: api_key = "..."
#
# [providers.anthropic]
# type = "anthropic"              # Anthropic Messages, and compatible APIs
# api_key_env = "ANTHROPIC_API_KEY"
#
# [models."openai/gpt-5.5"]
# provider = "openai"
# model = "gpt-5.5"
# protocol = "openai_responses"   # use the Responses API for this model
# max_context_size = 400000
# max_output_size = 128000
# capabilities = ["image_in", "thinking", "tool_use"]
#
# [models."anthropic/claude-sonnet-5-5"]
# provider = "anthropic"
# model = "claude-sonnet-5-5"
# max_context_size = 1000000
# max_output_size = 128000
# capabilities = ["image_in", "thinking", "tool_use"]
#
# To use your ChatGPT plan, or an OpenCode Go, Muse Code, Command Code, Grok or GitHub Copilot
# subscription, run `killi login`: it signs in and adds that provider with its models here.

# [thinking]
# enabled = false              # turns reasoning off unless the model is always_thinking;
#                              # otherwise each model uses its default_effort

[agent]
swarm = true                    # start in swarm mode: split work across subagents; false turns it off
swarm_parallel = {swarm_parallel}              # subagents a swarm runs at once
subagent_timeout = {subagent_timeout}           # minutes a subagent may run before it is stopped; 0 for no limit
verbosity = "normal"            # how long replies run; "ultra-concise" keeps them to the fewest words
# mode = "orchestrate"          # every subagent runs in the background while you keep talking; default "focus"
peers = true                    # other killi sessions here can see this one, ask it and message it
# max_steps = {max_steps}               # requests a turn no one watches (-p, subagents, peer tasks) makes before it wraps up; 0 = no limit
# max_steps_interactive = 0     # the same for a turn you watch in the terminal; default 0, no limit
# max_turn_seconds = 0          # shared root-turn limits, including subagents; 0 = unlimited
# max_turn_tokens = 0
# max_turn_requests = 0
# max_turn_subagents = 0

# Keep a provider to the models you want. A provider without an entry keeps every model.
# [models_filter.zai]
# include = ["glm-5.3", "glm-5.3-flash"]   # aliases or model ids; a trailing * is a prefix
# exclude = ["glm-5.3-preview"]
"#,
    )
}

const OPENAI: &str = r#"
[providers.openai]
type = "openai"
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[models."openai/gpt-5.5"]
provider = "openai"
model = "gpt-5.5"
protocol = "openai_responses"
max_context_size = 400000
max_output_size = 128000
capabilities = ["image_in", "thinking", "tool_use"]
"#;

const ANTHROPIC: &str = r#"
[providers.anthropic]
type = "anthropic"
api_key_env = "ANTHROPIC_API_KEY"

[models."anthropic/claude-sonnet-5-5"]
provider = "anthropic"
model = "claude-sonnet-5-5"
max_context_size = 1000000
max_output_size = 128000
capabilities = ["image_in", "thinking", "tool_use"]
"#;

pub(super) fn prompt_section() -> String {
    format!(
        "\n# The system prompt's guidance, sent first in every session. Edit it here, then /reload or\n\
         # start a new session; the environment, AGENTS.md files and skill names follow it. While this\n\
         # table is here, killi updates don't change your prompt; delete it to use the built-in text.\n\
         [prompt]\nsystem = '''\n{}'''\n",
        crate::prompt::DEFAULT
    )
}

pub fn init() -> Result<()> {
    let dir = killi_home();
    let path = dir.join("config.toml");
    if path.exists() {
        let text = fs::read_to_string(&path)?;
        let table: toml::Table = toml::from_str(&text)
            .with_context(|| format!("invalid config in {}", path.display()))?;
        if table.contains_key("prompt") {
            bail!("{} already exists and has a [prompt] table", path.display());
        }
        let mut file = fs::OpenOptions::new().append(true).open(&path)?;
        if !text.is_empty() && !text.ends_with('\n') {
            file.write_all(b"\n")?;
        }
        file.write_all(prompt_section().as_bytes())?;
        println!(
            "Added the system prompt to {} under [prompt]; edit it there.",
            path.display()
        );
        return Ok(());
    }
    write_template(&path)?;
    println!(
        "Wrote {}. Add a provider with /provider in a session, or edit it here.",
        path.display()
    );
    Ok(())
}

pub(super) fn starting_config() -> String {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let (openai, anthropic) = (set("OPENAI_API_KEY"), set("ANTHROPIC_API_KEY"));
    let mut text = String::new();
    if openai {
        text.push_str("default_model = \"openai/gpt-5.5\"\n");
    } else if anthropic {
        text.push_str("default_model = \"anthropic/claude-sonnet-5-5\"\n");
    }
    text.push_str(&template());
    if openai {
        text.push_str(OPENAI);
    }
    if anthropic {
        text.push_str(ANTHROPIC);
    }
    text
}

fn write_template(path: &Path) -> Result<()> {
    let dir = path.parent().expect("the config path has a folder");
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(dir)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path)?;
    file.write_all(starting_config().as_bytes())?;
    file.write_all(prompt_section().as_bytes())?;
    Ok(())
}

pub fn start_if_missing() -> Result<()> {
    let path = killi_home().join("config.toml");
    if path.exists() || !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Ok(());
    }
    write_template(&path)?;
    let config = Config::load()?;
    let mut configured = config.resolve(None).is_ok();
    if !configured && let Some(alias) = config.first_keyed() {
        set_default_model(&path, alias)?;
        configured = true;
    }
    eprintln!(
        "✻ Wrote a starting config to {}.{}",
        path.display(),
        if configured {
            ""
        } else {
            " Add a provider from the session with /provider."
        }
    );
    Ok(())
}
