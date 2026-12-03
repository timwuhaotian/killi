//! The /image flow: with an `[image]` table it asks what to draw and starts the call;
//! without one it first walks the setup — a service, its model, its key, a size — writes
//! the table, and then goes on with the picture the user asked for.

use super::super::*;
use super::image_options;

/// One setup answer still to come, in the order they are asked.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::tui) enum ImageStep {
    /// The service list is open, or about to be answered by name.
    Pick,
    BaseUrl,
    Model,
    Key,
    Size,
    /// Set up already: only the prompt is missing.
    Prompt,
}

/// The /image flow under way: the answers given so far, the `[image]` it started from for
/// prefilling, and the prompt waiting for the setup to finish (`/image a cat` typed before
/// any setup draws the cat once the answers are in).
pub(in crate::tui) struct ImageFlow {
    pub(in crate::tui) step: ImageStep,
    pub(in crate::tui) base_url: Option<String>,
    pub(in crate::tui) model: Option<String>,
    pub(in crate::tui) key: Option<String>,
    pub(in crate::tui) prompt: Option<String>,
    pub(in crate::tui) current: crate::config::ImageConfig,
}

impl ImageFlow {
    pub(in crate::tui) fn new(
        current: crate::config::ImageConfig,
        prompt: Option<String>,
    ) -> Self {
        Self {
            step: ImageStep::Pick,
            base_url: None,
            model: None,
            key: None,
            prompt,
            current,
        }
    }
}

/// The services the setup offers: a name, its base URL and a model to prefill, all edited
/// as the answers come in. "custom" asks for its URL instead.
pub(in crate::tui) const IMAGE_PRESETS: &[(&str, &str, &str)] = &[
    ("openai", "https://api.openai.com/v1", "gpt-image-1"),
    ("xai", "https://api.x.ai/v1", "grok-2-image"),
    (
        "siliconflow",
        "https://api.siliconflow.cn/v1",
        "Kwai-Kolors/Kolors",
    ),
    ("custom", "", ""),
];

impl App {
    /// /image with no `[image]` table (or `/image config`): pick a service, then answer for
    /// its model, key and size. The finished setup goes to the config as `Input::Image`.
    pub(in crate::tui) fn open_image_picker(
        &mut self,
        config: &Config,
        prompt: Option<String>,
    ) {
        let selected = IMAGE_PRESETS
            .iter()
            .position(|(_, base, _)| {
                !base.is_empty() && config.image.base_url.as_deref() == Some(base)
            })
            .unwrap_or(0);
        self.image = Some(ImageFlow::new(config.image.clone(), prompt));
        self.picker = Some(Picker::new(
            "Image service (OpenAI images API)".into(),
            image_options(&config.image),
            selected,
        ));
    }

    /// A service picked from that list: presets fill the base URL and prefill a model;
    /// "custom" asks for the URL first.
    pub(in crate::tui) fn image_pick(&mut self, preset: &str) {
        let Some(mut flow) = self.image.take() else {
            return;
        };
        let Some((_, base, model)) = IMAGE_PRESETS.iter().find(|(name, _, _)| *name == preset)
        else {
            return;
        };
        let current = flow.current.clone();
        if preset == "custom" {
            flow.step = ImageStep::BaseUrl;
            let prefill = current
                .base_url
                .clone()
                .filter(|url| {
                    !IMAGE_PRESETS
                        .iter()
                        .any(|(_, known, _)| !known.is_empty() && known == url)
                })
                .unwrap_or_else(|| "https://".into());
            self.image = Some(flow);
            return self.image_ask(
                "Base URL of the image service (its /images/generations is called):",
                Some(&prefill),
                false,
            );
        }
        flow.base_url = Some(base.to_string());
        flow.step = ImageStep::Model;
        let prefill = if current.base_url.as_deref() == Some(base) {
            current.model.clone().unwrap_or_else(|| model.to_string())
        } else {
            model.to_string()
        };
        self.image = Some(flow);
        self.image_ask("Image model:", Some(&prefill), false);
    }

    /// /image all set up but with nothing to draw yet: ask for the prompt.
    pub(in crate::tui) fn image_prompt(&mut self, current: crate::config::ImageConfig) {
        let mut flow = ImageFlow::new(current, None);
        flow.step = ImageStep::Prompt;
        self.image = Some(flow);
        self.image_ask("What should it draw?", None, false);
    }

    /// One question of the flow, as /web-search-config asks them.
    fn image_ask(&mut self, text: &str, prefill: Option<&str>, secret: bool) {
        self.search_question(text, Vec::new());
        if secret {
            self.asking.as_mut().expect("a question is open").secret = true;
        }
        if let Some(fill) = prefill.filter(|fill| !fill.is_empty()) {
            self.editor.insert(fill);
        }
    }

    /// One answer of the flow, checked as it comes in; the size is the last, and hands the
    /// setup (and the prompt waiting on it) to `Input::Image`.
    pub(in crate::tui) fn image_answer(&mut self, answer: &str, secret: bool) {
        let Some(mut flow) = self.image.take() else {
            return;
        };
        let answer = answer.trim();
        let echo = if answer.is_empty() {
            "(none)"
        } else if secret {
            "(set)"
        } else {
            answer
        };
        self.commit(format!("  {FIN}↳{RESET} {}", text::sanitize(echo)));
        match flow.step {
            ImageStep::BaseUrl => {
                if !(answer.starts_with("http://") || answer.starts_with("https://")) {
                    self.error("The service is its base URL, such as https://api.openai.com/v1.");
                    self.image = Some(flow);
                    return self.image_ask(
                        "Base URL of the image service (its /images/generations is called):",
                        Some(answer),
                        false,
                    );
                }
                flow.base_url = Some(answer.trim_end_matches('/').to_string());
                flow.step = ImageStep::Model;
                let prefill = flow.current.model.clone();
                self.image = Some(flow);
                self.image_ask("Image model:", prefill.as_deref(), false)
            }
            ImageStep::Model => {
                if answer.is_empty() {
                    // The bare Enter that picks no option lands here with the prefill gone:
                    // ask again rather than save a setup that can't draw.
                    self.error("Name the image model, such as gpt-image-1.");
                    self.image = Some(flow);
                    return self.image_ask("Image model:", None, false);
                }
                flow.model = Some(answer.to_string());
                flow.step = ImageStep::Key;
                let key = flow.current.api_key.clone();
                self.image = Some(flow);
                self.image_ask(
                    "API key (Enter for none, for a local service):",
                    key.as_deref(),
                    true,
                )
            }
            ImageStep::Key => {
                flow.step = ImageStep::Size;
                // Only OpenAI's API takes a `size`; another service may refuse the field,
                // so only its preset (or a size already configured) is prefilled.
                let size = flow.current.size.clone().unwrap_or_else(|| {
                    match flow.base_url.as_deref() {
                        Some("https://api.openai.com/v1") => "1024x1024".into(),
                        _ => String::new(),
                    }
                });
                flow.key = (!answer.is_empty()).then(|| answer.to_string());
                self.image = Some(flow);
                self.image_ask(
                    "Size as WIDTHxHEIGHT (clear it to let the service pick):",
                    Some(&size),
                    false,
                )
            }
            ImageStep::Size => {
                if !answer.is_empty() && !valid_size(answer) {
                    self.error("A size reads WIDTHxHEIGHT, such as 1024x1024.");
                    self.image = Some(flow);
                    return self.image_ask(
                        "Size as WIDTHxHEIGHT (clear it to let the service pick):",
                        Some(answer),
                        false,
                    );
                }
                let config = crate::config::ImageConfig {
                    base_url: flow.base_url.clone(),
                    model: flow.model.clone(),
                    api_key: flow.key.take(),
                    api_key_env: None,
                    size: (!answer.is_empty()).then(|| answer.to_string()),
                };
                self.next_input = Some(Input::Image(config, flow.prompt.take()));
            }
            ImageStep::Prompt => {
                if answer.is_empty() {
                    self.error("Say what to draw: /image <prompt>.");
                    self.image = Some(flow);
                    return self.image_ask("What should it draw?", None, false);
                }
                self.start_image(flow.current.settings(), answer.to_string());
            }
            ImageStep::Pick => {}
        }
    }

    /// Starts a generation beside the session; its answer lands in the input loop, which
    /// reports the saved path. One at a time.
    pub(in crate::tui) fn start_image(
        &mut self,
        settings: crate::image::Settings,
        prompt: String,
    ) {
        if self.image_gen.is_some() {
            self.notice("An image is already being generated; /image again once it lands.");
            return;
        }
        self.begin(Kind::Note);
        self.commit(format!(
            "{DIM}Generating with {}: {}…{RESET}",
            settings.model,
            text::sanitize(&prompt)
        ));
        let dir = self.cwd.clone();
        self.image_gen = Some(Box::pin(async move {
            let made = crate::image::generate(&settings, &prompt, &dir).await;
            (prompt, made.map_err(|e| format!("{e:#}")))
        }));
    }
}

/// Whether `size` reads as two numbers joined by an x, the shape every images API takes.
fn valid_size(size: &str) -> bool {
    let number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    match size.split_once(['x', 'X']) {
        Some((w, h)) => number(w) && number(h),
        None => false,
    }
}
