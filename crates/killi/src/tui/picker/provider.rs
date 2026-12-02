//! The /provider flow: the preset picked, its questions, and the key it takes.

use super::super::*;

/// A /provider flow between its questions: the preset being added. A preset needs only its
/// key; `custom` also collects its protocol, endpoint and name before the key.
pub(in crate::tui) struct ProviderFlow {
    pub(in crate::tui) preset: String,
    /// /provider custom's answers so far: the protocol, then the endpoint, then its name.
    pub(in crate::tui) protocol: Option<String>,
    pub(in crate::tui) endpoint: Option<String>,
    pub(in crate::tui) name: Option<String>,
}

/// A /provider custom flow's answers: the provider's name, protocol, endpoint and key.
pub(in crate::tui) struct CustomFlow {
    pub(in crate::tui) name: String,
    pub(in crate::tui) protocol: String,
    pub(in crate::tui) endpoint: String,
    pub(in crate::tui) key: String,
}

/// A /provider preset's question for its key; empty when killi knows no such preset.
fn provider_question(preset: &str) -> &'static str {
    match preset {
        "muse-code" => "Muse Code API key:",
        "opencode-go" => "OpenCode Go API key:",
        "command-code" => "Command Code API key:",
        "anthropic" => "Anthropic API key:",
        "gemini" => "Gemini API key:",
        "grok" => "xAI API key:",
        "kimi" => "Kimi API key:",
        "mimo" => "MiMo API key:",
        "minimax" => "MiniMax API key:",
        "qwen" => "Qwen API key:",
        "stepfun" => "StepFun API key:",
        "unisound" => "Unisound API key:",
        "zai" => "Z.AI API key:",
        "custom" => "API protocol:",
        _ => "",
    }
}

/// A /provider preset's explanation, and the question its key answers.
fn provider_setup(preset: &str) -> (&'static str, &'static str) {
    let note = match preset {
        "opencode-go" => {
            "Writes an `opencode-go` provider with the key, and the models Go serves. Usage: https://opencode.ai/console"
        }
        "command-code" => {
            "Writes a `commandcode` provider with the key, and the models the subscription serves. `killi login command-code` signs in with the browser instead."
        }
        "anthropic" => crate::config::ANTHROPIC_ABOUT,
        "gemini" => crate::config::GEMINI_ABOUT,
        "grok" => crate::config::GROK_ABOUT,
        "kimi" => crate::config::KIMI_ABOUT,
        "mimo" => crate::config::MIMO_ABOUT,
        "minimax" => crate::config::MINIMAX_ABOUT,
        "qwen" => crate::config::QWEN_ABOUT,
        "stepfun" => crate::config::STEPFUN_ABOUT,
        "unisound" => crate::config::UNISOUND_ABOUT,
        "zai" => crate::config::ZAI_ABOUT,
        "custom" => crate::config::CUSTOM_ABOUT,
        _ => crate::config::MUSE_ABOUT,
    };
    (note, provider_question(preset))
}

impl App {
    /// The /provider list: the presets killi knows how to add, marked when already in.
    pub(in crate::tui) fn open_provider_picker(&mut self, config: &crate::config::Config) {
        let mark = |on: bool| if on { " · signed in" } else { "" };
        let has = |ours: fn(&crate::config::Provider) -> bool| {
            config.find_provider(ours).is_some_and(|(_, key)| key)
        };
        let options: Vec<(String, String, PickerChoice)> = [
            ("muse-code", "Meta's Muse Code subscription, with the key from the muse CLI", has(crate::config::muse_ours)),
            ("opencode-go", "OpenCode Go, with the API key from its console", crate::login::opencode_go_signed_in()),
            ("command-code", "Command Code, with the API key from its account", crate::login::commandcode_signed_in()),
            ("anthropic", "Anthropic's API, with your API key", has(crate::config::anthropic_ours)),
            ("gemini", "Google's Gemini API, with your AI Studio key", has(crate::config::gemini_ours)),
            ("grok", "xAI's Grok API, with your API key", has(crate::config::grok_ours)),
            ("kimi", "Kimi's coding plan, with your API key", has(crate::config::kimi_ours)),
            ("mimo", "Xiaomi's MiMo, with your API key", has(crate::config::mimo_ours)),
            ("minimax", "MiniMax, with your API key", has(crate::config::minimax_ours)),
            ("qwen", "Qwen, with your API key", has(crate::config::qwen_ours)),
            ("stepfun", "StepFun, with your API key", has(crate::config::stepfun_ours)),
            ("unisound", "Unisound, with your API key", has(crate::config::unisound_ours)),
            ("zai", "Zhipu's Z.AI, with your API key", has(crate::config::zai_ours)),
            (
                "custom",
                "any OpenAI- or Anthropic-compatible endpoint; its models are picked from the list it serves",
                false,
            ),
        ]
        .into_iter()
        .map(|(name, blurb, on)| {
            (
                name.to_string(),
                format!("{blurb}{}", mark(on)),
                PickerChoice::Provider(name.into()),
            )
        })
        .collect();
        self.picker = Some(Picker::new("Provider to add".into(), options, 0));
    }

    /// `/provider <name>`: the preset's one question — its API key, pasted unseen. What the
    /// preset writes is said first, so the key's owner knows where it goes. `custom` asks
    /// its protocol, endpoint and key, then reads the models the endpoint lists.
    pub(in crate::tui) fn provider_pick(&mut self, preset: &str) {
        if provider_question(preset).is_empty() {
            return self.error(
                "Pick one of: /provider anthropic, gemini, grok, kimi, mimo, minimax, qwen, stepfun, unisound, zai, muse-code, opencode-go, command-code or custom.",
            );
        }
        let (note, question) = provider_setup(preset);
        self.provider = Some(ProviderFlow {
            preset: preset.to_string(),
            protocol: None,
            endpoint: None,
            name: None,
        });
        self.begin(Kind::Note);
        self.emit(Line::Words(format!("{DIM}{note}{RESET}"), 2));
        if preset == "custom" {
            self.custom_protocol_question();
        } else {
            self.search_ask(question, None, true);
        }
    }

    /// The custom flow's first question: which protocol the endpoint speaks.
    fn custom_protocol_question(&mut self) {
        self.search_question("API protocol:", vec!["openai".into(), "anthropic".into()]);
    }

    /// The preset's key: it goes to the config as the next input applies it.
    pub(in crate::tui) fn provider_answer(&mut self, flow: ProviderFlow, answer: &str) {
        if flow.preset == "custom" {
            return self.custom_answer(flow, answer);
        }
        let answer = answer.trim();
        if answer.is_empty() {
            let preset = flow.preset.clone();
            self.provider = Some(flow);
            self.error("Paste the key; nothing was changed.");
            return self.search_ask(provider_question(&preset), None, true);
        }
        self.commit(format!("  {FIN}↳{RESET} (set)"));
        self.next_input = Some(Input::Provider(flow.preset, answer.to_string()));
    }

    /// `/provider custom` between its questions: the protocol, the endpoint's URL, a name
    /// for the provider (prefilled from the URL), then the key, pasted unseen. Each answer
    /// is echoed; the key's list call runs as the next input applies it.
    pub(in crate::tui) fn custom_answer(&mut self, mut flow: ProviderFlow, answer: &str) {
        let answer = answer.trim();
        if flow.protocol.is_none() {
            if answer != "openai" && answer != "anthropic" {
                self.error("Pick openai or anthropic.");
                self.provider = Some(flow);
                return self.custom_protocol_question();
            }
            self.commit(format!("  {FIN}↳{RESET} {answer}"));
            flow.protocol = Some(answer.to_string());
            self.provider = Some(flow);
            let question = if answer == "anthropic" {
                "Base URL, such as https://api.anthropic.com:"
            } else {
                "Base URL, such as https://api.openai.com/v1:"
            };
            return self.search_ask(question, None, false);
        }
        if flow.endpoint.is_none() {
            let protocol = flow.protocol.clone().expect("the protocol was answered");
            let question = if protocol == "anthropic" {
                "Base URL, such as https://api.anthropic.com:"
            } else {
                "Base URL, such as https://api.openai.com/v1:"
            };
            if !(answer.starts_with("http://") || answer.starts_with("https://")) {
                self.error("The endpoint is its URL, starting http:// or https://.");
                self.provider = Some(flow);
                return self.search_ask(question, Some(answer), false);
            }
            // Anthropic's paths start at /v1, which killi adds itself; a base ending in it
            // would double up.
            let url = answer.trim_end_matches('/');
            let url = if protocol == "anthropic" {
                url.strip_suffix("/v1").unwrap_or(url)
            } else {
                url
            };
            self.commit(format!("  {FIN}↳{RESET} {}", text::sanitize(url)));
            flow.endpoint = Some(url.to_string());
            self.provider = Some(flow);
            let suggested = crate::config::custom_suggested_name(url);
            return self.search_ask(
                "Provider name, as /model lists its models:",
                Some(&suggested),
                false,
            );
        }
        if flow.name.is_none() {
            let suggested = crate::config::custom_suggested_name(
                flow.endpoint.as_deref().expect("the endpoint was answered"),
            );
            let name = if answer.is_empty() {
                suggested
            } else {
                crate::config::custom_name(answer)
            };
            self.commit(format!("  {FIN}↳{RESET} {}", text::sanitize(&name)));
            flow.name = Some(name);
            self.provider = Some(flow);
            return self.search_ask("API key:", None, true);
        }
        if answer.is_empty() {
            self.error("Paste the key; nothing was changed.");
            self.provider = Some(flow);
            return self.search_ask("API key:", None, true);
        }
        self.commit(format!("  {FIN}↳{RESET} (set)"));
        self.next_input = Some(Input::CustomFetch(CustomFlow {
            name: flow.name.clone().expect("the name was answered"),
            protocol: flow.protocol.clone().expect("the protocol was answered"),
            endpoint: flow.endpoint.clone().expect("the endpoint was answered"),
            key: answer.to_string(),
        }));
    }

    /// Closes the custom models list without writing: Esc or Ctrl+C on its picker.
    pub(in crate::tui::picker) fn custom_cancelled(&mut self) {
        if self.custom.take().is_some() {
            self.notice("/provider custom cancelled; nothing was changed.");
        }
    }
}
