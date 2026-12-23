use super::*;

pub(super) type BannerBlock = (Rc<dyn Fn(usize) -> Vec<String>>, usize, usize);

pub(super) type PendingAside = (
    String,
    Pin<Box<dyn Future<Output = Result<(String, Usage)>>>>,
);

pub(super) type PendingRecap = Pin<Box<dyn Future<Output = Result<(String, Usage)>>>>;

pub(super) type PendingSuggestion = Pin<Box<dyn Future<Output = Result<String>>>>;

pub(super) type PendingSearxng = Pin<Box<dyn Future<Output = std::result::Result<String, String>>>>;

pub(super) type PendingImage =
    Pin<Box<dyn Future<Output = (String, std::result::Result<PathBuf, String>)>>>;

pub(super) type PendingPeerAsk = Pin<Box<dyn Future<Output = PeerAnswer>>>;

pub(super) struct PeerAnswer {
    pub(super) id: u64,
    pub(super) from: Option<u32>,
    pub(super) question: String,
    pub(super) answer: Result<(String, Usage)>,
    pub(super) reply: live::Reply,
}

pub(super) struct PeerTask {
    pub(super) view: Rc<RefCell<live::TaskView>>,

    pub(super) waiting: Option<oneshot::Sender<Value>>,

    pub(super) watchers: Rc<RefCell<Vec<mpsc::UnboundedSender<String>>>>,

    pub(super) cancel: Option<oneshot::Sender<()>>,

    pub(super) stopped: bool,

    pub(super) ended: Option<u64>,
}

pub(super) type PendingPeerTask = Pin<Box<dyn Future<Output = String>>>;

pub(super) enum Ended {
    Done(Result<(String, Stop)>),
    Interrupted,
}

#[derive(Clone, Copy)]
pub(super) struct Totals {
    pub(super) requests: u32,
    pub(super) tool_calls: u32,
    pub(super) prompt: u64,
    pub(super) cached: u64,
    pub(super) completion: u64,
}

impl Totals {
    pub(super) fn of(agent: &Agent) -> Self {
        let usage = &agent.stats.usage;
        Self {
            requests: agent.stats.requests,
            tool_calls: agent.stats.tool_calls,
            prompt: usage.prompt,
            cached: usage.cached,
            completion: usage.completion,
        }
    }
}

pub(super) enum Input {
    Prompt(String, Vec<Image>),

    Command(String, String, Vec<Image>),

    Schedule(u64, String),

    Shell(String),
    Resume(PathBuf),
    Model(String),

    BackupModel(String),

    Advisor(String),
    Effort(String),

    Theme(String),

    Mcp(String, bool),

    McpAuth(String),

    Prune(usize),

    Search(String, Option<String>, Option<String>),

    Image(crate::config::ImageConfig, Option<String>),

    Provider(String, String),

    CustomFetch(CustomFlow),

    CustomProvider(CustomFlow, Vec<String>),

    PairModel(Role, String),

    PairEffort(Role, String),

    Wake,
    GoalResume,
    GoalDeadline,

    Quit(bool),
}

pub(super) enum LastEnd {
    Done,
    Failed,
    Interrupted,
}

pub(super) struct Running {
    pub(super) id: String,
    pub(super) icon: &'static str,
    pub(super) summary: String,
    pub(super) label: Option<String>,
    pub(super) started: Instant,
}

pub(super) struct Asking {
    pub(super) question: Question,
    pub(super) selected: usize,

    pub(super) internal: bool,

    pub(super) secret: bool,
}

pub(super) struct PastAsk {
    pub(super) text: String,
    pub(super) options: Vec<String>,
    pub(super) selected: usize,
    pub(super) answer: String,
}

#[derive(Default)]
pub(super) struct Status {
    pub(super) model: String,

    pub(super) model_alias: String,

    pub(super) backup: Option<String>,

    pub(super) backup_alias: Option<String>,

    pub(super) thinking: String,
    pub(super) window: Option<u64>,
    pub(super) context: u64,
    pub(super) branch: Option<String>,
    pub(super) prompt: u64,
    pub(super) cached: u64,
    pub(super) completion: u64,
}

pub(super) struct App {
    pub(super) out: Stdout,
    pub(super) width: usize,
    pub(super) height: usize,

    pub(super) cursor_row: usize,

    pub(super) shown: Vec<String>,
    pub(super) shown_col: usize,

    pub(super) pending: Vec<String>,
    pub(super) editor: Editor,
    pub(super) markdown: Markdown,

    pub(super) partial: String,

    pub(super) preview_cache: Option<(String, usize, u64, Vec<String>)>,

    pub(super) stream: text::Sanitizer,

    pub(super) reasoning: text::Sanitizer,

    pub(super) held_blank: bool,

    pub(super) last_blank: bool,
    pub(super) last_kind: Kind,
    pub(super) thinking: Option<(Instant, String)>,
    pub(super) running: Vec<Running>,

    pub(super) swarm: Option<swarm::Swarm>,
    pub(super) todos: Vec<Todo>,

    pub(super) todos_expanded: bool,
    pub(super) asking: Option<Asking>,

    pub(super) ask_past: Vec<PastAsk>,

    pub(super) ask_view: Option<usize>,

    pub(super) ask_corrections: Vec<String>,
    pub(super) picker: Option<Picker>,

    pub(super) theme_before_preview: Option<String>,

    pub(super) search: Option<SearchFlow>,

    pub(super) provider: Option<ProviderFlow>,

    pub(super) image: Option<ImageFlow>,

    pub(super) image_gen: Option<PendingImage>,

    pub(super) custom: Option<CustomFlow>,

    pub(super) searxng: Option<PendingSearxng>,

    pub(super) skydive: Option<skydive::Panel>,

    pub(super) updates: Updates,

    pub(super) next_input: Option<Input>,

    pub(super) schedules: Schedule,

    pub(super) scheduled: Option<u64>,

    pub(super) effort_later: Option<String>,

    pub(super) entries: Vec<Entry>,

    pub(super) skills: crate::skills::Skills,
    pub(super) model_choices: Vec<Item>,
    pub(super) effort_choices: Vec<Item>,
    pub(super) theme_choices: Vec<Item>,
    pub(super) menu_selected: usize,

    pub(super) menu_text: String,

    pub(super) menu_closed: Option<String>,

    pub(super) files: Option<Vec<String>>,

    pub(super) files_gen: u64,

    pub(super) file_menu_cache: Option<(String, u64, Option<Suggestions>)>,
    pub(super) busy: Option<Instant>,

    pub(super) retry: Option<(u32, Instant)>,

    pub(super) snapshotting: bool,

    pub(super) snapshot_seq: usize,

    pub(super) details: Vec<(String, String)>,

    pub(super) detail_back: usize,

    pub(super) ctrl_o_taught: bool,
    pub(super) status: Status,

    pub(super) needs_provider: bool,

    pub(super) turn_out_base: u64,

    pub(super) streamed_bytes: u64,
    pub(super) controls: Controls,
    pub(super) spinner: usize,
    pub(super) exit_armed: Option<Instant>,
    pub(super) queued: Vec<String>,

    pub(super) send_now: bool,

    pub(super) swarm_send_armed: bool,

    pub(super) aside_asked: Option<String>,

    pub(super) later_noted: bool,

    pub(super) aside: Option<(String, Instant)>,

    pub(super) held_asides: Vec<Line>,

    pub(super) held_prompt: Option<(String, Vec<Image>)>,

    pub(super) auto_recap: bool,
    pub(super) recap: Option<PendingRecap>,

    pub(super) recap_unsaved: Option<String>,

    pub(super) suggesting: Option<PendingSuggestion>,

    pub(super) suggestion: Option<String>,

    pub(super) complete_at: Option<Instant>,
    pub(super) last_end: Option<LastEnd>,
    pub(super) cwd: PathBuf,
    pub(super) notify_after: Duration,

    pub(super) sees_images: bool,

    pub(super) since_banner: Option<SinceBanner>,

    pub(super) content_rows: usize,

    pub(super) fullscreen: bool,
    pub(super) history: History,

    pub(super) view_rows: usize,

    pub(super) selection: Option<Selection>,

    pub(super) drag: Option<(usize, usize)>,

    pub(super) pressed: Option<(Spot, Instant, usize)>,

    pub(super) input_first: usize,

    pub(super) input_rows: InputRows,

    pub(super) todo_rows: Option<(usize, usize)>,

    pub(super) banner_resumed: bool,

    pub(super) banner_highlight: Option<Instant>,

    pub(super) idle_mark: Option<Instant>,

    pub(super) mark_drawn: bool,

    pub(super) mark_rect: Option<banner::Place>,

    pub(super) mark_click: Option<(Instant, f32)>,

    pub(super) branch_at: Option<Instant>,

    pub(super) live: Option<live::Registration>,

    pub(super) peers: Option<mpsc::UnboundedReceiver<live::Incoming>>,

    pub(super) peer_asks: FuturesUnordered<PendingPeerAsk>,
    pub(super) peer_asking: Vec<(u64, String, String, Instant)>,
    pub(super) peer_ask_id: u64,

    pub(super) peer_tells: usize,

    pub(super) peer_tasks: Vec<PeerTask>,

    pub(super) peer_running: FuturesUnordered<PendingPeerTask>,

    pub(super) peer_task_id: u64,

    pub(super) undo_warned: bool,

    pub(super) pair_ctl: Option<PairControls>,

    pub(super) pair_cfg: PairConfig,

    pub(super) pair_setup: Option<PairSetup>,

    pub(super) pair_driving: bool,

    pub(super) pair_interrupt: bool,

    pub(super) bg_rx: Option<mpsc::UnboundedReceiver<crate::agent::BgFuture>>,
    pub(super) bg_running: FuturesUnordered<crate::agent::BgFuture>,

    pub(super) wakes: usize,

    pub(super) wake_held: bool,

    pub(super) undo_wake: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum PairStep {
    MentorModel,
    MentorEffort,
    ExecutorModel,
    ExecutorEffort,
    Task,
}

pub(super) struct PairSetup {
    pub(super) step: PairStep,
    pub(super) mentor_model: String,
    pub(super) mentor_effort: String,
    pub(super) executor_model: String,
    pub(super) executor_effort: String,

    pub(super) config_only: Option<Role>,
}

#[derive(Default)]
pub(super) struct SinceBanner {
    pub(super) banner: usize,
    pub(super) lines: Vec<String>,

    pub(super) rows: usize,
    pub(super) resumed: bool,

    pub(super) block: Option<BannerBlock>,
}

#[derive(PartialEq, Clone, Copy)]
pub(super) enum Kind {
    None,
    Text,

    Tool,

    Note,
}

pub(super) enum Idle {
    Continue,
    Exit,
    Input(Input),
}
