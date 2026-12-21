use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::json;

pub const TASK_TIMEOUT: u64 = 600;

pub const MAX_TASK_TIMEOUT: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskState {
    #[default]
    Submitted,

    Working,

    InputRequired,
    Completed,
    Failed,
    Canceled,

    Rejected,
}

impl TaskState {
    pub fn terminal(self) -> bool {
        !matches!(self, TaskState::Submitted | TaskState::Working)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            TaskState::Submitted => "submitted",
            TaskState::Working => "working",
            TaskState::InputRequired => "input-required",
            TaskState::Completed => "completed",
            TaskState::Failed => "failed",
            TaskState::Canceled => "canceled",
            TaskState::Rejected => "rejected",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskView {
    pub id: String,

    pub from: Option<u32>,

    pub prompt: String,
    pub state: TaskState,

    pub since: u64,

    pub report: Option<String>,

    pub log: Option<PathBuf>,

    pub message: Option<String>,
}

pub fn event_line(state: TaskState, message: Option<&str>) -> String {
    let mut line = json!({"state": state});
    if let Some(message) = message {
        line["message"] = json!(crate::llm::truncate(message, 200));
    }
    line.to_string()
}

pub fn view_line(view: &TaskView) -> String {
    let mut line = json!({"state": view.state});
    if let Some(report) = &view.report {
        line["report"] = json!(report);
    }
    if let Some(message) = &view.message {
        line["message"] = json!(message);
    }
    line.to_string()
}

pub fn task_owner(id: &str) -> Option<u32> {
    id.split('-').next().and_then(|pid| pid.parse().ok())
}
