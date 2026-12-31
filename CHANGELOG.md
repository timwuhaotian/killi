# Changelog

Notable changes to killi. `install.sh` and `killi update` install the latest GitHub Release
and verify its asset digest; the versions below match `Cargo.toml`.

## Unreleased

## 0.20.0 — 2026-12-31

- The Skydive panel is a Liquid Glass surface on macOS 26 and later (a rounded, masked HUD on earlier macOS), with a tinted backdrop that keeps its text readable over light apps in Dark Mode and transparent rounded corners.

## 0.19.3 — 2026-12-31

- GitHub Copilot subscriptions work in killi: `killi login copilot` uses GitHub's device sign-in, exchanges the GitHub token for a short-lived Copilot API token, and adds a `copilot` provider with the models your plan serves. It supports models on the Responses, Chat Completions and Anthropic Messages endpoints.

## 0.19.2 — 2026-12-31

- Windows arm64 is now supported: `killi-windows-arm64.exe` is published on GitHub Releases and `killi update` picks it on Windows arm64.
- `/prune` now shows an animated removal indicator and supports `Esc` cancellation; cancellation finishes the active removal and stops before the next session.

## 0.19.1 — 2026-12-30

- On macOS, `/skydive` now recognizes Kil when its session server stays running through a Kil upgrade. The host terminal remains off limits.

## 0.19.0 — 2026-12-30

- On macOS 14+, `/skydive` starts in Text without requesting the microphone. Switch to Audio in the panel, or use `/skydive default audio` to start with dictation. `/skydive default text` switches the default back. The panel keeps your draft when switching, and speech failures leave typing available.
- Skydive follows the current `/model` without automatic advisor or backup calls. Short explanations no longer trigger an extra request just because no tool ran. Changing window contents no longer count as identical results when scrolling.
- Stop takes priority over a pending model response. Closing the panel, changing sessions or switching to a model without image support revokes control. Pointer input rechecks focus and coverage before acting.
- `/session` and `/usage` now include recorded requests, tool calls and tokens from before a resume.

## 0.18.4 — 2026-12-30

- Natural repeat stops now enter tool-loop recovery, and continuing or reopening a session rebuilds the exact call guard instead of restarting the loop. Guarded `task_output` polls are blocked and stop on the first post-recovery repeat.

## 0.18.3 — 2026-12-29

- When the agent keeps requesting a blocked tool call, killi now summarizes progress once and lets it try a different approach. The original call stays blocked. Asking for it again stops the turn, and continuing or reopening the session does not run it again.

## 0.18.2 — 2026-12-29

- Killi now catches loops where the model repeats long reasoning while changing tool arguments. It skips the third batch and stops the turn if the next reply repeats it again.

## 0.18.1 — 2026-12-29

- A blocked repeat now warns once without claiming the command ran again. Continuing a session after a repeat stop tells the model why it stopped, even after reopening.

## 0.18.0 — 2026-12-29

- Fresh subagents and swarms can use `worker_model` and `worker_effort`. Both are optional. Forks still inherit the parent’s model and effort.
- `agent_swarm` accepts `shared_context` for common findings. Long reports keep both ends so the parent can see final status lines.
- Background reports and their delivery records are saved together. Compaction links to omitted user requests and no longer replays requests invented in summaries.
- Advisor-reviewed `-p` and `--json` runs return the corrected answer without rejected drafts. Interactive streaming is unchanged.
- `grep` supports `offset` and returns continuation offsets. Large MCP listings are paged; `schema` inspects a tool by exact name without running it.
- Anthropic retries preserve block order after a rejected thinking signature. Sibling skill commands share one copy of their parent instructions per prompt.
- Capability tests require successful tool and verifier exits. Reports include tokens and requests per accepted task on matched runs.

## 0.17.8 — 2026-12-29

- Correct Apple silicon binary architecture validation during release builds.

## 0.17.7 — 2026-12-29

- Windows release publishing now reads source and metadata files as UTF-8 and handles non-UTF-8 command output without failing.

## 0.17.6 — 2026-12-29

- Windows release publishing now handles non-UTF-8 command output without failing.
- Release builds verify the Rust host architecture, validate cross-compiled Apple silicon binaries without executing them, and allow cold snapshot initialization enough time on loaded macOS runners.
- The homepage now centers on a replayable terminal session showing killi's interface and workflow.

## 0.17.5 — 2026-12-29

- Release builds now verify the Rust host architecture, validate cross-compiled Apple silicon binaries without executing them, and allow cold snapshot initialization enough time on loaded macOS runners.
- The homepage now centers on a replayable terminal session showing killi's interface and workflow.

## 0.17.4 — 2026-12-29

- Esc keeps the swarm panel visible with frozen timers, call counts and each member's last action. After an interruption or provider limit, use `/swarm resume` in the same session to continue unfinished work in the background. Completed reports are reused. You can switch models first.
- Windows x64 builds are now available as `killi-windows-x64.exe` on GitHub Releases, with support for `killi update`.

## 0.17.3 — 2026-12-28

- The idle planet is redrawn as a banded, evenly lit Saturn with a wide, unbroken ring. A highlight laps the ring every 5 seconds with `✦` sparks following it, and a click now spins the planet one full turn so it settles without a jump.
- The working island is redesigned. Its ground is a slow drift of the skin's colors with a crest of light running through it. Each action has its own moving icon: a moon circling a planet for `working`, a breathing core for `thinking`, a running wave for `writing`, a ball swinging along a line for `retrying`. When the action changes, the island flares and springs to its new width.
- After 1.5 seconds a short maxim in the skin's accent writes itself at the end of the working row and stays through `working` and `writing`, giving way to another every 11.5 seconds. The snapshot words get a one-line gloss there instead (`contrapposto`: “Weight on one foot.”). It never moves the figures. A narrow row drops `to interrupt` to make room, or leaves the maxim out.
- The snapshot word leaves the working row when the snapshot finishes. It used to stay for the whole turn, hiding `thinking` with its summary, `writing` and `working`.

## 0.17.2 — 2026-12-28

- `/advisor` lists `Off` first in the model picker instead of appending it only when an advisor is set.
- The working island displays throughput as `t/s` instead of `tps`.

## 0.17.1 — 2026-12-27

- The working island shows the session's average tokens per second beside the output count, once a second of generation has been streamed.

## 0.17.0 — 2026-12-27

- Releases are built for macOS Apple silicon, macOS Intel, Linux x64 and Linux arm64 by a tag-triggered GitHub Actions workflow. Binaries are GitHub Release assets, not files in git.
- `install.sh` and `killi update` use the GitHub releases API and verify each asset's SHA-256 digest and version. The installer requires Python 3 for strict metadata validation. `KILLI_RELEASES_URL` still supports raw-manifest mirrors.
- Existing pre-0.17 installations need one manual reinstall because the old raw `releases/` download path is removed.

## 0.16.11 — 2026-12-27

- The idle planet is smaller and uses Braille subcells for a finer outline. Clicking it now spins and flashes the planet with an expanding shockwave; the click target follows the history area in fullscreen and mouse capture is enabled for the inline idle planet. Status-word highlights are brighter and longer, with sparkles at the peak.

## 0.16.10 — 2026-12-27

- The idle ringed planet is smaller and finer-grained: each terminal cell now draws two vertical pixels, so the planet and its ring come out sharper. The ring is wider and brighter, in warm ivory against the blue planet, which is dimmed outside its glint so the ring stands out.

## 0.16.9 — 2026-12-27

- The idle planet is smaller and now wears a tilted ring, bright where it passes in front of the planet and dim behind it. Its highlights are stronger: a sunlit glint, a brighter rim and more frequent twinkles.

## 0.16.8 — 2026-12-27

- The fresh-session center mark is now a static pixel-planet mosaic with sparse, randomly timed local highlights. Clicking it casts a brief flare across the pressed side instead of pushing or rotating the old turning K.

## 0.16.7 — 2026-12-26

- Plan mode now highlights the prompt's top and bottom borders and `❯` marker in teal, so an active plan session is obvious at a glance.

## 0.16.6 — 2026-12-26

- Status words shimmer again. The banner’s highlight sweeps across each word, even when the terminal is too narrow to show the planet.

## 0.16.5 — 2026-12-26

- A small ringed planet animates to the left of each status word, replacing the mirrored waves and shimmer. The text stays still, and the planet disappears when space is tight so the timer and `Esc` hint keep their place.

## 0.16.4 — 2026-12-26

- The working island shows the full action immediately, with a soft shimmer and mirrored waves. In narrow terminals the waves give way to the timer and `Esc` hint.
- Menus make the selected name stand out from its description. The highlight now covers the entire row, including the indentation on wrapped choices.

## 0.16.3 — 2026-12-26

- `/pair` is removed, including its commands, setup flow, model capabilities and execution logic. The `advisor` tool and automatic advisor orchestration are unchanged and remain the supported way to get a second model's advice.
- Sessions that only ran the removed `/pair` feature keep their parent and child logs when resumed. Empty sessions still clean themselves up, including after a retry, model switch or taking back the first prompt; ordinary log metadata no longer counts as history.

## 0.16.2 — 2026-12-25

- Advisor failure-reason redaction now covers every credential in a message, not only the first per kind: a loop restarted at the first `[redacted]` and stopped there, leaving later `Bearer` tokens or repeated `api_key`/`access_token` values in clear text. It is now a single forward scan that handles repeated `Bearer` tokens, URL `api_key`/`apikey`/`access_token` parameters, and JSON secret fields with a delimiter check, and no longer treats a bare key-name mention without a delimiter as a secret.
- Restore the `## 0.16.0` changelog heading that the `0.16.1` entry had overwritten, which had merged `0.16.0` bullets into the `0.16.1` release notes.

## 0.16.1 — 2026-12-25

- A failed `advisor` call now logs its `error` reason on the `advisor` log entry — for the orchestrator's automatic plans and reviews as well as the model's own `advisor` tool call, covering provider errors and replies that had no text. Bearer tokens and key/token parameters in the reason are redacted and it is capped at 500 characters; stored history and successful entries are unchanged. `scripts/sessions.py` collects them as `advisor_errors` and lists each session's failure reasons in its findings.

## 0.16.0 — 2026-12-25

- The orchestrator's advice is shown instead of hidden: every plan and review note appears in a purple `◆ Advisor` block naming the model and the stage, folded to five rows with the rest behind a press on its bottom edge (`Ctrl+O` shows it in full outside fullscreen). A review that answers DONE stays silent, the `advisor` tool's advice uses the same block, and the `The orchestrator asked the agent to keep going.` line is gone.

## 0.15.5 — 2026-12-25

- The banner keeps only the name, version and tagline beside the small six-row `killi` logo: the model, folder and setup lines that 0.15.4 brought back are gone again.

## 0.15.4 — 2026-12-25

- The banner shows the model, the folder and the setup lines again (rules with their token count, memory, skills, prompt and later), beside the small six-row logo as before the 0.14.3 redesign.

## 0.15.3 — 2026-12-25

- `[agent] compact_at` accepts a percentage of the model's context window as a string, e.g. `compact_at = "80%"` (context already used; the output reserve still counts before the trigger), alongside the existing token count. The default is now 70% of the window instead of 60%; a percentage is capped at 85%, falls back to 256000 tokens when the window is unknown, and `"0%"` disables proactive compaction.

## 0.15.2 — 2026-12-24

- `/skydive` no longer closes with an error when the microphone is missing, denied or fails to start (or speech recognition is unavailable or keeps failing): the panel switches to a text field and typed instructions reach the agent the same way speech does, with Skydive app control staying enabled until the panel closes.

## 0.15.1 — 2026-12-23

- Advisor and orchestrator requests now forbid tool calls while keeping tool definitions needed to replay history. Tool-only, empty and output-truncated replies report the actual problem instead of `no answer`, and their provider usage is still billed and logged.

## 0.15.0 — 2026-12-23

- `/skydive` replaces `/computer-use` on macOS 14+: a voice panel above every app listens, and the agent opens apps, clicks and types for you. The open panel is the permission, so there is no approval prompt per action and no bundle id to name; closing it (`/skydive` again, its close button) revokes access. Mute and stop are on the panel; Esc twice stops the task. `/skydive zh-CN` picks the language.
- The `computer` tool is now `skydive` and has an `open` action. `/computer-use` and `KILLI_COMPUTER_APP` are gone.
- The large banner logo is uppercase `KILLI` again, drawn in the same half blocks with the one-pixel bevel shadow and smooth gradient, ten rows tall and thirty-seven columns wide so windows from 72 columns up still get the full logo.

## 0.14.3 — 2026-12-23

- The banner's logo is a semibold lowercase `killi` drawn in half blocks with a one-pixel bevel shadow, ten rows tall like the 0.14.2 logo but with clean letterforms and a smooth left-to-right gradient; the lines beside it sit centered. `scripts/frames.py` and `scripts/screenshot.py` draw half blocks as the terminal does.

## 0.14.2 — 2026-12-23

- An `advisor` log entry carries `stage`: `plan` or `review` for the orchestrator's automatic calls, `tool` for the model's own `advisor` call. `scripts/sessions.py` counts them per stage; entries from older versions read as unknown.
- The startup banner hides the model, folder and setup detail lines, enlarges the KILLI logo, and gives the idle turning mark more room (up to 28 rows).

## 0.14.1 — 2026-12-22

- `advisor_model` now orchestrates every session by default: the advisor reads the conversation before each root turn and before the turn ends, hands the agent its next task and reviews the result (up to three reviews a turn, none while background work runs or the reply asks the user something). A session whose advisor is unset, can't answer or fails goes on without it after one notice; `advisor_orchestrate = false` keeps only the `advisor` tool.

## 0.14.0 — 2026-12-22

- Models now resolve an explicit capability matrix: tool use, image input, thinking, always-thinking, Fast and Persistent support. Provider sync updates its own `catalog_capabilities` layer without replacing user overrides; text-only models stay usable for advisors but cannot drive root agents or subagents.
- `/goal` is a persisted state machine: working, resting, blocked and done, with an optional deadline and reason. State survives compaction and resume, passed deadlines block work until extended or removed, and only a working goal blocks exits or automatic wakes.
- New `[agent] max_turn_seconds`, `max_turn_tokens`, `max_turn_requests` and `max_turn_subagents` bound one root turn and its advisor, fallback, compaction, subagents and swarm work together. Unset or `0` leaves each limit unlimited.
## 0.13.4 — 2026-12-22

- Session-init and `/new` banners now run a ttfx-inspired specular highlight across the full logo or compact wordmark, then return to the normal gradient.

## 0.13.3 — 2026-12-21

- Recap content now sits below its heading instead of sharing the heading row.
- The default terminal UI is quieter: muted accents, softer bands and rules, a less bright banner, and reduced ember and mark lighting. Warning and error states remain distinct.
- Removed non-critical source comments while preserving safety and task markers.

## 0.13.2 — 2026-12-20

- Swarm mode now shows `{{item}}` correctly and accepts unambiguous `{item}` shorthand.
- HTTP 400/403 responses with an explicit `insufficient_quota` code or type now report a spent quota. Retry rules are unchanged.
- `scripts/sessions.py` includes failures before the first usage record, preserves full diagnostics in JSON, and corrects reasoning retention and cache statistics when fields are missing.

## 0.13.1 — 2026-12-20

- Completed tool calls now show a tool-specific symbol instead of the same tick: files, edits, shell commands, searches, web requests, memory, subagents, skills, MCP and computer control each have their own mark. Failures keep the cross and running calls keep their spinner.

## 0.13.0 — 2026-12-20

- On macOS 14+, use `/computer-use once com.apple.TextEdit` to let a vision model work with TextEdit for one turn. Omit `once` for the current session. `/computer-use` shows status and `/computer-use off` revokes access.
- Each action requires approval and shares a screenshot of the selected foreground window with the next model request. Screenshots stay out of session history; typed text and model replies do not. Avoid sensitive windows.

## 0.12.6 — 2026-12-03

Fixes from a review of the newest 50 sessions (0.9.33–0.12.5).

- A swarm's requests are paced after a rate limit. Every subagent of a session used to sleep to the same cooldown and fire together, over the limit again (one day: 3,029 retries and 3.3 hours of backoff in 21 minutes; reproduced on 0.12.5 with 725 retries). Now the session's requests start at least a spacing apart once a 429 has been seen: 1 s, doubling up to 8 s on each further 429 and shrinking by a quarter after every successful reply until it is gone. The wait shows as “pacing the provider's rate limit” and doesn't count against the request's retries.
- A provider that sends no cache field is logged as `"cached": null`, not `0`: `cm1/qwen3.8-flash-next` read 35% cached over 73 turns while its cache was hitting all along. `scripts/sessions.py` reports such turns as unknown and leaves them out of the cached share.
- Subagents are no longer offered `advisor` and `exit_plan_mode`, which always refused their calls; in plan mode they're told to write the plan in their final message. The main session's tool list is unchanged.
- A `grep`, `rg`, `diff`, `which` or `pgrep` that finds nothing at the end of a pipeline is an answer, not a failed command (“exited with code 1 (`grep` matched nothing)”); 86 of 779 bash failures in the review were of this kind. A failing stage before it still fails.
- A compaction summary that comes back as tool calls, or empty, is asked for once more with the calls answered “Not run”, instead of dropping the compaction and postponing the next try.
- A gateway's HTML error page is logged as its text, a reasoning-only reply that is retried names its token cost, and `web_search` only asks for an API key when none is set.
- A line of bash output longer than 2,000 characters is cut (the whole output is still spilled to the file), like `read`.
- `scripts/sessions.py` counts prompts hidden behind reminder blocks, measures request times without retry waits, and finds a fixed `sleep` anywhere in a command; `scripts/probe.py` trusts a provider's `ca_file`.

## 0.12.5 — 2026-12-03

- `/image [<prompt>|config]` generates a picture into the working folder through any service that speaks the OpenAI images API. With no `[image]` table (or with `config`) it sets the service up step by step — a preset (OpenAI, xAI, SiliconFlow) or any endpoint, then its model, key and size — writes `[image]` to the config and goes on to draw the prompt that waited on it. The generation runs beside the session and reports the saved `image-<time>.png` path; `@`-naming it shows it to the model.

## 0.12.4 — 2026-12-03

- The stricter resend after a provider rejects a request's shape also leaves out a tool call no result answers, so Anthropic's “`tool_use` ids were found without `tool_result` blocks” is cured by the resend instead of ending the turn.

## 0.12.3 — 2026-12-03

Fixes from a bug hunt across the whole crate.

- A provider's 400 that merely contains “immediately” or “intermediate” is no longer read as a rejected image: the media words are matched as words, and a conversation without images is never rewritten for one. Before, such a rejection replaced every image in history with a placeholder and skipped the stricter resend.
- Plan mode refuses four commands it let through: `git branch` and `git tag` where `-l` is only the value of `--format` or `--sort` (which creates the ref), either with `--no-list`, a sed `r` file name followed by a `w` on the next line, and GNU `sed -l <word> '<script>'`.
- A folder with its own git repository no longer turns undo off. One without a commit made every snapshot fail; nested repositories are now left out of snapshots, and undo leaves them alone.
- One unreadable server in `mcp.json` or `.mcp.json` (a number where a string belongs) costs only that server, and it and a file that doesn't parse are reported at startup instead of every server vanishing silently.
- Chinese and Japanese text wraps where the row ends. A long run without spaces after a bullet, a number or a short word was pushed whole to the next row, leaving the marker alone on its line; the prompt wrapped the same way. Closing punctuation stays with the character before it.
- Two MCP brokers starting at once no longer both bind the socket, and a broker that exits removes the socket only if it is still its own.
- `grep` with `context` prints the lines that fit when a block of joined matches alone passes the 50 KB budget, instead of nothing.
- A resumed session is no longer told its turn was interrupted when the log ends in killi's own notes: after `/compact` while idle, or reminders left by a prompt taken back.
- `\` then Enter continues the line only with the cursor at the end; elsewhere it deleted the character before the cursor and never sent.
- A message that opens with a path (`/Users/me/app.log 里的报错是什么意思`) is sent as a message, not refused as an unknown command.
- The cursor at the end of a line that exactly fills the prompt's width is drawn on that line, not on the next one.
- A clipped Chinese label no longer runs one column over (the status line's `Esc to interrupt` flickered to `interrup…`), and the `/resume` list cuts prompts by columns, so Chinese gets as much of the row as English.
- Control characters in a paste are dropped instead of reaching the terminal from the prompt; very deep indentation no longer makes a wrapped row wider than the window.
- An MCP server's `ping` is answered, and its other requests get “method not found”, on both the direct and the broker path.
- Removing a provider's retired models from `config.toml` keeps the comments above the next table.
- A cut-off reply the model abandoned for tool calls is no longer glued to the front of the final answer a subagent or `-p` returns.
- `killi tell` and `ask` accept any text within the 8 KB limit, however much of it JSON has to escape.
- On Linux, files on filesystems without inode flags or hard links (NFS, SMB, FAT, 9p) can be written and edited.
- A stream whose last event has no trailing newline is read whole, and parallel tool calls that share an index and carry no id stay separate calls.
- A session with paused background work resumed with `-p` tells the model that no report will arrive from it in that run.

## 0.12.2 — 2026-12-03

- `/mcp auth <server>` gives an MCP server a fresh start so it can re-authenticate: a stdio server behind the shared broker is stopped whole and started anew, so its own login runs on a new process, and an HTTP one is simply reached again; the tools it lists are reported.
- A turn of yours that ends on a short reply before any tool ran is sent back once, whatever words it stopped on: the model is told to start the work with a tool call or confirm in one sentence that the reply is the whole answer. This generalizes the guard that covered only skill turns, so an announcement in any phrasing or language (a bare “查 U 盘文件系统格式和 Linux 兼容性。”) no longer ends the turn. Subagents and peer tasks are exempt — their short replies are reports — and a genuine short answer costs one confirming request.
- The `/resume` and `killi -r` list shows where each session was left, not only how it began (`first prompt → latest prompt`), so several sessions in one folder, say five terminal tabs, can be told apart.

## 0.12.1 — 2026-12-02

- A provider can name a `ca_file`: a PEM certificate the client trusts on top of the public roots, so an endpoint on a private CA — a self-hosted model server on a LAN or VPN, such as a vLLM behind `https://10.x.x.x` — works without dropping TLS verification.

## 0.12.0 — 2026-12-02

- Hooks can also be listed in `~/.killi/settings.json` in Claude Code's own shape, after the ones in `config.toml`, so a tool that installs Claude Code hooks — an agent manager such as Orca — can install them for killi the same way.
- `killi --resume <id>` takes a session id as well as a log path: the id each hook gets as `session_id`, looked up among this folder's sessions.

## 0.11.0 — 2026-12-02

- A bare `killi` continues the session in this folder that ended without being quit: a closed terminal or tab, an agent manager such as Orca restarting, a kill, a crash or the computer restarting. killi notes in the log when it takes a session up and when the user leaves it (`/exit`, Ctrl+D, `/new`, `/resume`), so only a session cut off that way is continued, and only when no session the user quit since is newer. `/new` starts a fresh one; `killi "<prompt>"`, `-c` and `-r` are unchanged.

## 0.10.0 — 2026-12-02

- A request a provider rejects for its shape (roles that must alternate, a tool result that doesn't follow its call, an empty text block, a duplicate or orphan tool-call id) is now sent once more in a stricter shape before the turn ends. Only the copy is reshaped — the stored history and the prompt-cache prefix stay as they were — and a request the provider still refuses ends the turn with the same message it always did.
- The date is no longer frozen in the system prompt. It rides with the first request instead, so a session started or resumed late in the day works from today's date rather than the one the binary was built with, and a reminder says so again when the day turns under a running session.
- A provider that rejects a signed thinking block no longer makes every later request fail on it: the signature is remembered on the client, and the block is left out of the requests that follow.
- A model that cannot turn thinking off is asked without the `disabled` field, instead of being refused for it.
- The interleaved order of thinking, text and tool-call blocks is kept as the provider delivered it, so a signature still binds to the blocks that came before it.
- A reply with nothing in it — no text, no tool call — is asked again instead of ending the turn.
- A resumed session says which killi version started it, and keeps the size its last compaction compacted to, so a history that cannot shrink further is not compacted again on every resume.
- A resumed session keeps delegating past the subagent logs its earlier children left, instead of restarting at `agent-1` among names already in use.
- `/undo` runs its git work on a blocking thread: the screen keeps drawing and the prompt stays editable while it works, and Esc gives up on it — the snapshot is kept, so the undo can be tried again.
- A paste of an image is read off the runtime thread, so a slow shrinker no longer freezes the screen.
- Reading a file refuses a path that is not a regular file, and a file over 10 MB is refused with its size rather than read.
- An image that could not be shrunk below 4 MB is no longer sent whole; the tool says how to shrink it first.
- A skill's front matter is read from the first 4 KB of its `SKILL.md` rather than the whole file.
- A `task_output` wait now looks past the calls that were skipped for a message the user typed, so their results no longer bury the answer.
- The notes a hook leaves are neutralized before they reach the model, so a hook cannot write into the prompt the way a reminder would.
- The socket folder a live session or the MCP broker uses is only accepted when it is this user's own private folder, so another user who pre-creates it loose cannot put a fake socket there.
- `killi update` reads the manifest and the binary at the release tag, so one update is made of one commit's files; the staging file is created new and never overwrites another file, and `install.sh` writes beside the target and renames it into place.
- The CI workflows pin their actions to full commit SHAs, run the capability tasks' own verification, and install `cargo-audit` at a fixed version that fails on warnings and yanked crates.

## 0.9.34 — 2026-12-02

- A provider that counts its whole output as reasoning (`reasoning == completion - 1`) no longer produces a false "reasoning was hidden" warning or loss count. The log keeps whether reasoning actually arrived separate from whether billing proves it was withheld; `scripts/sessions.py` applies the same exclusion to older logs.

## 0.9.33 — 2026-12-01

- The status line shows the thinking effort as its value alone (`high`) and the swarm chip as `swarm`, dropping the `effort` word and the `mode` suffix.

## 0.9.32 — 2026-12-01

- A `/btw` question on its way to the model now reads as the user's own question in the live area (`❯ btw <question> · 2s`, the question in bold) instead of looking like one more of killi's running tool calls.

## 0.9.31 — 2026-12-01

- The "you have made this similar call" reminder no longer fires when the model pages through a long file or searches one folder for different things. Of 143 such reminders in past sessions, 124 were for exactly that, and models answered them by switching tools or planning reads around the warning. A read now counts only when it mostly returns lines already read in the turn, and a grep or glob only when it runs the same pattern again; the reminder comes at the third such repeat and says what was repeated.

## 0.9.30 — 2026-12-01

- A model behind a gateway that carries state in its tool-call ids (Gemini's thought signature, for one) no longer fails with a 400 on the request after its first tool call. Ids are kept exactly as the provider sent them, and only Anthropic, Responses and CommandCode requests map an id their API wouldn't accept, the same way on every request.
- The swarm mode reminder now tells the model to hand every part of a task to one `agent_swarm` call, where items past `swarm_parallel` queue their turn, instead of running the same template as sequential batches: a 32-allowed session reviewed 10 PRs as two 5-item swarms one after the other.

## 0.9.29 — 2026-12-01

- A piped command whose `grep` matched nothing (`grep x f | head`) is no longer reported as failed: a stage that exits 1 counts as an answer when it runs grep, egrep, fgrep, zgrep, rg, ag, ack, diff or cmp. One glm-5.4 session showed 66 such false "tool errors". Exit 2 or more, or any other failed stage, still fails the command.
- Two piped commands started in the same microsecond no longer share a status file, which let the second one's failed stage pass as success.

## 0.9.28 — 2026-11-30

- A new icon: the one-stroke K and its coral dot in grains, lit from above in iced-coffee's blues with a few embers drifting off, on a night plate — the same construction as Tap's and Kil's icons.

## 0.9.27 — 2026-11-30

- The working row no longer shows its ice-cube spinner in front of the action word. In its place embers rise in a strip of braille dots on each side of the word (`tui/banner/embers.rs`), after the motes round tap's wordmark: each in its own time, swaying, fading in and out once a trip, in the logo's gradient. The word keeps its fade-in and two sparkles.

## 0.9.26 — 2026-11-30

- A model with a `display_name` is looked up by its alias again. Its effort list comes from its own `support_efforts` instead of the common levels a nameless model gets, the model picker marks the active model.

## 0.9.25 — 2026-11-30

- Starting or resuming a session no longer fails with "session is in use" when its log's lock was held only for an instant: by another killi checking whether that session still runs (the `/resume` list, `-c`, pruning old logs), or by a command forked at that moment. The lock is tried for half a second before the log counts as a running session's.
- Two killis listing sessions at the same moment no longer take each other's check for a running session, which could mark an idle session as running or make `-c` skip the newest one.

## 0.9.24 — 2026-11-29

- Esc on a turn no longer loses what its subagents had used. The requests, tokens and tool calls of subagents still working inside an `agent` or `agent_swarm` call when the turn is interrupted are counted in that turn's cost line and the session's totals.
- A background task stopped while it was in the middle of a step leaves its counts too; they are added at the session's next step.

## 0.9.23 — 2026-11-29

- A regression in 0.9.22: quitting with background subagents paused ("Pause them") could leave the commands they were running alive after killi exited. They are ended with the session again.
- What a stopped background task used is counted. The requests, tokens and tool calls of a subagent stopped with `task_stop`, and of a stopped swarm's members, finished or not, now join the session's totals and the turn's cost line; they used to vanish with the task.

## 0.9.22 — 2026-11-29

- `task_stop` on a background swarm says what the subagents that had already finished reported, with the ones still working marked as stopped. Their finished work used to be dropped with the task.
- A background subagent is stopped the moment `task_stop` returns, not up to a tenth of a second later, so a `git` command in the same reply is no longer refused because that task "works in this tree right now".
- A resumed session no longer sends a background subagent its task a second time when that subagent had compacted its conversation before the session stopped; one that had already finished delivers its report instead of starting over.

## 0.9.21 — 2026-11-29

- A turn that ends while background subagents still work is no longer sent back for the open items on its task list. Those items are the subagents' work, and the reminder's "if work is left, do it" sent the model back to waiting on them with `task_output` instead of ending the turn, so no report could start a turn of its own. The list is asked about again once that work has ended.
- A `task_output` wait on one background subagent stops at once when another's report is already waiting, not only when one ends during the wait. A report that landed while the model was still answering used to sit behind the whole wait, up to 300 seconds.

## 0.9.20 — 2026-11-28

- killi learns how you like work done. When you correct or redirect it on something that would come up again in other work, the agent saves it to your memory on its own, marked `(learned)`, once as the turn ends. It saves at most one a turn and keeps at most 8; the oldest learned entry gives way first, and your own entries are never dropped for one. `/memory` shows them, `/memory forget N` drops one, and `/remember` with the same text makes it yours.

## 0.9.19 — 2026-11-28

- A reply that stops where the work was meant to start is sent back twice instead of once, the second time told not to announce the step again but to make the call or say what blocks it. Detection no longer needs the whole reply to be short: a long reply whose last sentence carries a strong signal (a coming phase, a step in progress, "let me…", "now I'll…") counts, as do bare Chinese next actions with no subject ("提交推送，然后部署。", "现在实测一次。"). A plain "I'll …" closing a long summary still ends the turn, as does advice that hands the next step to the user.

## 0.9.18 — 2026-11-28

- A compaction keeps the newest steps word for word after the summary (about 80,000 characters at most, never more than a quarter of the conversation), so the model goes on from the results it was just working with instead of reading the same files again. Signed thinking blocks are dropped from the kept steps, as the Claude API requires once the history before them is replaced.
- After a compaction killi says again what it holds itself: the task list while items are open, and the commands and background subagents still running. The summary used to be the only carrier, and the model often rebuilt the list only after the stale-list reminder.
- A session resumed after a compaction keeps its task list; it used to come back empty.
- After a compaction an identical call runs again instead of being answered "Not run again": the results that refusal pointed at went with the old messages. Nested `AGENTS.md` files are named again when their folders are next touched, and a subagent that starts fresh is told of the ones its parent already heard about.
- Switching models with `/model` no longer compacts a conversation that fits: the size the previous model billed stays the estimate until the new one reports its own, instead of a character count two to three times as high.
- A turn that outgrows the context window a second time compacts again instead of ending on the provider's error.
- A reply that hits the output limit while the model is still thinking is no longer kept in the conversation (one such thought was 500,000 characters), and the model is told to settle the next step and act instead of to "continue".
- A subagent, `killi -p --json` or a task from another session returns its report even when the open-task reminder made its last reply a one-line pointer to it.
- A request cut at 4,000 characters by a compaction is saved whole beside the session, the note says where, and a later compaction no longer shortens the note to a count of its own characters.
||||||| Stash base

## 0.9.17 — 2026-11-27

- Notifications never open Script Editor. killi no longer posts them through `osascript` (or `notify-send`): a click on one could not find the pane. Terminals that show OSC 9 (Kil, iTerm2, WezTerm, Ghostty, kitty) still get the banner with its text, and every other terminal gets a plain bell.
- killi reports what it is doing with the Program Status escape (OSC 7501): working, done or failed with the reply's first line, and waiting on a question. Orca shows it beside the pane, and a finished turn in a hidden Orca tab notifies as Orca and opens that pane; other terminals ignore it.
- `[agent] notify = false` turns every notification, bell and status report off. killi's own pty scripts (`frames.py`, `live_check.py`) set it, so their scripted questions and peer messages no longer surface as stale banners.

## 0.9.16 — 2026-11-26

- The idle K above a fresh session's prompt fills the rows it is given: it was drawn at about two thirds of its height, so it looked small in a short window whatever the rows spare.

## 0.9.15 — 2026-11-26

- The turning K above a fresh session's prompt breathes: full and bright each time it faces you, easing smaller and dimmer through the turn. In fullscreen mode a left-click on it pushes it — it swells, flares and twists away from the side you clicked, then settles. It is also drawn taller, 18 rows instead of 16 where the window has the room.

## 0.9.14 — 2026-11-26

- The turning ice cube above a fresh session's prompt is now killi's K with its coral dot, drawn in braille dots under studio light: it turns, rests facing you, and melts into the ice cube and back over each loop. Fixed the cube keeping a stray coral dot, the 1 s clocks (background work, questions from other sessions) freezing while it turns, its 25 fps redraw running when no room shows it, and a redrawn banner reviving it after the first prompt.

## 0.9.13 — 2026-11-26

- A new session shows an ice cube turning in the blank rows between the banner and the prompt, in the logo's colors, until the first prompt is sent. It appears on start-up and after `/clear` (not on a resumed session), in both inline and fullscreen mode, and only uses rows that are otherwise blank: a menu, a picker or a short window takes its room first.

## 0.9.12 — 2026-11-26

- While a `/goal` is set, a turn no longer ends on a reply that leaves the goal short. Before the turn ends, the model is asked to check the goal itself: keep working if anything is unfinished or unverified, show the proof and point you to `/goal done` if it is done, or say in one line what blocks it (including you having said to stop or wait). The check comes back only after more work, at most three times a turn, and is skipped in plan mode, in `-p` runs and while background work is still running.

## 0.9.11 — 2026-11-25

- When `edit` finds its `old_string` more than once, the error now says which lines the copies are on ("Found 3 matches for old_string in f.rs at lines 2, 5 and 9"), so the model can widen the right one instead of searching the file for them.

## 0.9.10 — 2026-11-25

- `ask_user_question` options that a model writes as XML elements inside a string (`<description>…</description><option>…</option>`, the shape MiniMax sends) are shown and answered as "label — description", like the object shape, instead of drawing the raw tags in the picker. The label may sit in an `option`, `label`, `text`, `value`, `title` or `name` element and the description in a `description`, `desc`, `detail`, `details` or `summary` one; a string with any other markup stays as it is.

## 0.9.9 — 2026-11-25

- `/advisor <alias>` sets an advisor: usually your strongest model, saved as `advisor_model` so every session can use it. A session that starts with one has an `advisor` tool; when the model wants a second opinion (before committing to an approach, when stuck, before calling long work done), the advisor reads the whole conversation and its advice comes back as the call's result, drawn under the call. `/advisor` alone opens a picker with an Off row, and `/advisor off` drops it. A session that started without the tool gets it from `/new`. The advisor's tokens count in the session's totals but not its context, and a failing advisor never stops the turn.

## 0.9.8 — 2026-11-25

- A new icon: one letter K drawn as a single stroke, with a coral dot for the "i" of killi, on the dark slate squircle. One shape, one accent, and it still reads at 32 pixels.

## 0.9.7 — 2026-11-25

- The inline live area no longer repeats its rows when something writes to the terminal behind killi's back. While the UI runs, killi points its stderr at /dev/null, so a forked child's message before it starts its command (macOS's "MallocStackLogging: can't turn off malloc stack logging") no longer scrolls the screen under the redraw. stderr goes back to the terminal whenever killi gives the terminal back: on quitting, a crash, Ctrl+Z and the interactive shell.

## 0.9.6 — 2026-11-25

- Swarm mode tells the model how many subagents a swarm runs at once, so a swarm the user allows 32 of at a time is planned with that many items instead of the five the model picked on its own. A cap changed with `/swarm parallel <n>` is said again, and a resumed session says the cap it has now.

## 0.9.5 — 2026-11-24

- `killi login` no longer reprints the whole service list on every ↑/↓: the picker redraws over its previous frame instead of relying on a saved cursor.

## 0.9.4 — 2026-11-24

- A subagent that runs too long is stopped and reported as timed out, with how long it ran, its requests and tool calls, and its log, instead of holding a whole swarm for an hour. `[agent] subagent_timeout` sets the minutes (default 30, 0 for no limit). A timeout isn't a provider limit, so the rest of a swarm keeps running.
- A subagent's log records its thinking effort in its `session` line, as the main session's does.

## 0.9.3 — 2026-11-24

A stability release for the agent loop and its harness, from a full audit of both.

- A session that was compacted (`/compact`, or automatically) is no longer deleted when you leave before the next reply; the compaction summary counts as something said.
- `/undo` no longer deletes files that were gitignored before the turn: a `.gitignore` the turn rewrote or deleted (including one that ignores itself, like `*` in a folder's own `.gitignore`), and files over 50 MB, which snapshots now skip, stay where they are. After a turn whose snapshot failed or was skipped, `/undo` says so once instead of silently going back two turns. Snapshot git commands stop after 60 s; Esc while a slow snapshot finishes skips it and stops its git, and the screen stays live while it finishes. The snapshot store is cleaned up: leaked index files are removed, a repo whose project folder is gone is deleted, and `git gc` runs at most daily on repos no session is using.
- Turns nobody watches have a step limit: `-p`, subagents, swarm members, background agents and peer tasks wrap up after `[agent] max_steps` requests (default 200, `0` for none) with one last request that may not call tools, and stop with `step_limit` (`-p` exits 1). Turns you watch have no limit unless `max_steps_interactive` sets one.
- Provider errors are read the same way across all four protocols, mid-stream included: string error codes for rate limits, spent quota and context length now take effect; a gateway's numeric code (zai `1302`) no longer fails the turn; unknown codes are judged by their text; more "context too long" wordings trigger compaction instead of the backup; `retry-after-ms` is honoured, and an error body is read only up to 8 KB.
- A refusal or content filter, or a request the provider rejects as malformed (400/422), no longer moves the session to its backup model; an out-of-credit rejection, an unknown model, a bad key, server errors and rate limits still do. After a switch the session stays on the backup until `/model` returns to the primary, which arms the backup again; the status line follows the switch. Compaction summaries also fall back to the backup, and their retries show.
- A final 429 asking for a long wait no longer makes later requests sleep silently for that long; a shared rate-limit wait now shows as a retry and stays within the request's budget.
- A finish at the context window (`model_context_window_exceeded`, `model_length`) keeps the reply as cut off; DeepSeek's `insufficient_system_resource` is retried; refusals (`refusal`, `content_filter`, `content-filter`, `sensitive`) say so with their own hint.
- A tool call cut off by the output token limit is answered with the "send smaller pieces" hint instead of running with empty arguments. Tool-call fragments a provider streams without an index or with a repeated name no longer split or double a call.
- `killi -p` prints only finished replies on stdout: the partial text of a failed attempt is dropped (and noted on stderr) before a backup answers or an error is reported, while the accepted part of a reply continued past the token limit stays. `killi -p … | head` and `killi task --follow … | head` end quietly instead of crashing. Ctrl+C prints what the reply had so far and logs why the run ended. Parallel tool calls each get their own stderr line.
- Signals and crashes leave a record in the session log (`signal`, and the crash's source location).
- Image reads and browser screenshots shrink in the background with a 20 s limit, so a hung `sips`, ImageMagick or ffmpeg no longer freezes killi; on Linux without ImageMagick, ffmpeg now actually shrinks large images. Pasted clipboard images go to a private folder per paste.
- A command that writes a lot of output (`cat` of a huge file, chatty dev servers) no longer stalls the session once its output passes 16 MB.
- Hooks: a hook that starts something in the background (`afplay x &`) no longer stalls until its timeout, and its deny still applies; hook output is capped; `{"continue": false}` from a Stop or SubagentStop hook ends the turn, as in Claude Code; what a PostToolUse hook says reaches the model as a reminder. `UserPromptSubmit` runs only for prompts you type, not subagents' or swarm members'; `SessionStart` says `resume` for a resumed session.
- Reminder-like tags in tool output, files and web pages are escaped whatever their case, spacing or invisible characters. The session goal and the subagent rules are real reminders again: they no longer appear as typed prompts in history, pickers or compaction, and the goal is announced again after a compaction.
- MCP: a shared server that stops reading its input, or leaves a request unanswered after its session gave up, is stopped and restarted on the next call; stopping a server ends everything it started (the `node` behind `npx`); a server whose `initialize` timed out is reported at once to other sessions; HTTP servers that forget a session get a new one; a non-UTF-8 or overlong line no longer closes the connection; eager servers get 30 s each at startup. killi checks the broker's folder and socket belong to you before sending a server's environment.
- Compaction: a failed automatic compaction waits for the conversation to grow before trying again, instead of retrying before every step; a provider that sends no usage no longer keeps automatic compaction from firing; prompts kept through a compaction are cut by characters, so Chinese prompts keep their full 4,000.
- Resuming a session restores its swarm mode and task list, and shows the notices about it (a different folder, skipped log lines) right away.
- Plan mode reads a command the way bash does, so quoting, escapes, comments, heredocs, `$$`, line continuations, brace expansion and redirects can no longer hide a write or a second command, and flags that write or run programs behind read-only names are refused (`git --output`, `git grep -O`, `sed w`/`e`, `xargs -I`/`-J` into the command name, `uniq` with a glob, `rg --hostname-bin`, cargo/go/pnpm/npm options that write or run code). Plan-mode git can't run a bare repository's hooks. Many safe commands it used to refuse now run: `grep -E 'a|b'`, `rg '-> Result'`, `git stash list`, `git reflog`, `cargo fmt --check`, `test -d x && …`, `… || true`, `od`, `xxd`, and `2>/dev/null` or `>&2` redirects. The checks stay fast on any command, however long.
- Pressing Esc on a plan approval makes the agent stop and wait for you instead of revising and asking again.
- What you type during `/btw`, `/recap`, `/compact`, `/schedule` or `/provider` goes back into the prompt when it finishes (Esc drops it and says "Cancelled.") instead of reaching a later turn. Answer corrections are in English.
- A `killi send` task is refused while the receiving session is in plan mode, is marked as a peer's request, can't write your memory, fires SubagentStop rather than the session's hooks, and is reported failed (not completed) when it stops at the step limit.
- Spilled tool output is readable only by you, and session folders are made private even if they already existed. A log write that fails partway no longer loses the next record. `/prune` holds a session's lock while deleting it.
- Session review scripts count "Interrupted before…" results as failures; a call cut off by a crash says it may have partly run.

## 0.9.2 — 2026-11-24

- `/provider gemini` adds Google's Gemini 4 models on Gemini's OpenAI-compatible API with an AI Studio key. Requests to Gemini leave out `prompt_cache_key`, which it refuses, and send each turn's thought signatures back on the tool calls they came with; calls without one (made by another model) carry Google's documented placeholder. There is no `killi login gemini`: Google allows third-party tools only an API key, not Gemini CLI's Google sign-in.
- `/provider grok` adds xAI's Grok 4.7, 4.6 and 4.3 on its Responses API with a key from console.x.ai. `killi login grok` uses a SuperGrok or X Premium subscription instead, through the same device sign-in the agents xAI supports use: you confirm a code in any browser (so it works over SSH), and killi keeps the token in `~/.killi/grok.json`, refreshes it as it expires, and sends it only to api.x.ai. killi isn't one of the agents xAI names, so xAI may turn a plan away (HTTP 403); a key then still works.

## 0.9.1 — 2026-11-23

- `grep` names a file once per block of matches instead of on every line, and `glob` stops at the same output limit as the other tools instead of only at 1,000 files, so long paths no longer fill the whole result.
- `edit`'s "could not find" error now names the line that contains the text when it was taken from a longer line.
- `read`'s description says its images are shown only for models that can see them, which is what a model without vision gets told at read time.
- A command with a pipe reports the failure a later stage hides: `npm test 2>&1 | tail -40` failed, and the result now says so instead of the exit code of `tail`. A background task that fails this way reports the failure too.
- `agent_message` reaches every subagent of a running swarm, not only a single subagent, so a redirect sent to a swarm lands.
- A `task_output` with `wait` is refused right after the user sent a message that has no reply yet; answer the user first.
- `write` no longer refuses a new file in a folder macOS tags (`~/Downloads`), and `com.apple.macl` never counts as an attribute a replacement would lose.
- A subagent's short final reply in Chinese that announces a step under way ("正在验证…") gets the same reminder an English one does, so a swarm item reports a result instead of a next step.
- Plan mode no longer refuses read-only commands for a false reason: a `|`, `;` or `&` inside quotes is text (`grep -E 'agent|run'`), `git -C <dir> log` counts as `git log`, and `xargs wc -l` as `wc`. Writers behind those names (`git -C <dir> checkout`, `xargs sort -o out`) and `git -c <name>=… <command>` are still refused.
## 0.9.0 — 2026-11-23

- `/provider custom` adds any OpenAI- or Anthropic-compatible endpoint: pick the protocol, paste its base URL and API key, name the provider (prefilled from the URL's host), then tick the models to write from the list the endpoint serves. Anthropic endpoints have a trailing `/v1` normalized away, and their model list is read in full rather than the first page of 20. Models land as `[models."<name>/<id>"]` with tool use, the key in `config.toml` readable only by you.

## 0.8.14 — 2026-11-23

- `web_search` can ask Keenable: `provider = "keenable"` under `[search]`, or pick it in `/web-search-config`. Without a key it uses Keenable's public endpoint (rate limited per IP); with `api_key` or `api_key_env` it uses the keyed endpoint. Brave stays the default, and the fallback chain after the provider is unchanged. A 529 overload answer, like a 429 or 5xx, is retried once before the next source.

## 0.8.13 — 2026-11-21

- `killi update` no longer depends on `shasum`/`sha256sum` being present and working: the downloaded binary is hashed in-process, so an update on a minimal Linux install (where a broken `shasum` made the checksum come back empty) now completes. `install.sh` falls back through `openssl` and `python3` and says which tool is missing.

## 0.8.12 — 2026-11-21

- A subagent is told which model and effort it runs on, like the session that spawned it: the
  model reminder is no longer kept to the top level, so a review (or any skill) that runs in a
  subagent — the `pr-review-all` fan-out, for one — knows what to report instead of printing
  the runner's name and `unknown` for the effort. The reminder also names the model's display
  name, so a footer can show it rather than an API id.

## 0.8.11 — 2026-11-20

- An Anthropic Messages request rejected for one named thinking signature retries once without
  that block in the retry payload; the saved conversation stays intact.
- Session usage records include time to first output; `scripts/sessions.py` reports it when present.
- `scripts/probe.py` explains why a provider without an API key cannot be probed instead of crashing.

## 0.8.10 — 2026-11-20

- The model is now told its API model id and thinking effort in one reminder on its first step
  and again whenever they change (`/model`, `/effort`, a backup fallback, or after compaction),
  so a skill that reports who did the work no longer has to guess and print `unknown` for the
  model (and sometimes the effort). The reminder is appended like the mode notes, so the
  system prompt and its cache are untouched; a resumed session keeps the values it ended on.

## 0.8.9 — 2026-11-20

- A reply ending "… — now verifying the edge cases." (or "Then pushing.") is taken as an announced
  next step, like one that opens with the verb. A reminder that led to tool calls no longer uses
  up the turn's one reminder, so a later stop is asked to go on too.

## 0.8.8 — 2026-11-20

- `killi "<prompt>"` (or `--prompt`) starts the interactive session and sends the prompt as its
  first turn, so agent managers that launch `killi` with a prompt — Orca detects the binary on the
  PATH and runs it in a terminal — open straight into work instead of an empty prompt. It is the
  interactive counterpart of `-p`, and the two are refused together.
- The terminal title (OSC 0) now shows `killi · <folder> · <model> · working/idle`, updated only
  when it changes and stripped of control bytes, so an agent manager's tabs and status read the
  session's state without parsing its screen.

## 0.8.7 — 2026-11-20

- The model on the banner and status line, and in `/model` / `/backup-model`, is now its
  `display_name` (e.g. `Claude Sonnet 5.5`) instead of the full `provider/model` alias, which
  ellipsised mid-id at narrow widths; the alias stays the identity for `-m`, `/model` and the log.
- `/provider` presets now declare the full thinking levels their models actually take
  (GLM-5.3: `low/high/max`; Claude Sonnet 5.5, MiniMax: five levels; Kimi: three), so `/effort`
  lists them all; already-added models keep their old list until re-added.

## 0.8.6 — 2026-11-20

- A 429 that says a quota ran out gets one more attempt 30 s later before it counts as a spent
  plan. Some gateways word a per-minute token limit that way, and it used to kill subagents
  after a single attempt while the same model kept answering the others.
- A `task_output` wait on a background subagent also returns when another background task
  ends, so that report isn't held back, and a wait that runs out reminds the model the report
  comes by itself, so it can end its turn instead of waiting again.
- After a turn that stopped on an error, the next prompt tells the model it stopped on an
  error, naming it, instead of saying the user interrupted it.
- A resumed session numbers new tasks past every task id its history already names.

## 0.8.5 — 2026-11-19

- `killi login chatgpt` no longer calls your same ChatGPT account a different one. A credentials
  file that stored the whole ID token in its `subject` field never matched the fresh `sub` claim,
  so signing in again always refused. The stored subject is now read as that token's `sub`, and a
  successful sign-in rewrites it as the bare claim.

## 0.8.4 — 2026-11-19

- Subagents send the provider their session's own cache key instead of one
  of their own, so their first request reuses the session's cached system prompt and tools on
  providers that key their cache by it (on Meta, about 19k tokens per subagent).
- `scripts/sessions.py` counts a session's subagents and tasks, and flags a last prompt no
  request answered; `scripts/probe.py cache` probes Responses API models and takes
  `--other-key`.

## 0.8.3 — 2026-11-19

- A killi session opened in the same repository but never given a prompt no longer counts as
  another session working there: the agent isn't told to leave its changes alone, git that
  moves the tree isn't refused for it, and /undo doesn't warn about it. A resumed session still
  counts from the start.

## 0.8.2 — 2026-11-19

- A request dropped before it finished (Esc, or a turn abandoned while the provider stalled or
  retried) now leaves an `abort` entry in the session log, with how long it ran and whether a
  first token came, after the retries it waited through. `scripts/sessions.py` reports dropped
  requests that got no token for 30 s.
- A subagent sends the provider a conversation id of its own,
  `<session id>/agent-N`, instead of `agent-N`, which every session's first subagent shared.
  Forks and tasks from other sessions keep the session's id.

## 0.8.1 — 2026-11-19

- While the model works out a suggestion, the prompt shows a shimmering `suggesting…` island
  until it lands: in place of the empty prompt's hint after a turn, and just after the cursor
  when a typed draft pauses.

## 0.8.0 — 2026-11-19

- A subagent no longer holds the conversation. Type while one works and it moves to the
  background as a task: the agent reads your message at once, can tell the subagent about a
  change with the new `agent_message` tool, and gets its report when it ends. A report that
  arrives while the session is idle starts a turn by itself (at most 10 between your messages,
  and none right after you press Esc).
- `/mode` now picks how subagents run: `focus` (the default, described above) or
  `orchestrate`, where every subagent starts in the background and the agent stays free to
  talk. Set it for good with `mode = "orchestrate"` under `[agent]`.
- Reply length moved from `/mode` to `/verbosity` (`[agent] verbosity`). An existing
  `mode = "ultra-concise"` line keeps working and moves to `verbosity` the next time either
  setting is saved.
- Quitting while background subagents work asks whether to pause or stop them; resuming the
  session continues paused ones from where they were. `/undo` waits while they work.

## 0.7.3 — 2026-11-19

- A short reply that names the next phase as a fragment, such as "Fix-first phase starting, 3
  at a time." or "Phase A next: 12 resolve groups.", no longer ends the turn with the work
  undone: the agent is asked once to go on. Ultra-concise replies wrote announcements this
  way, and two `/pr-handle-all` runs stopped on them.

## 0.7.2 — 2026-11-19

- A connection lost mid-session, such as when a Mac wakes from sleep and its network isn't
  back yet, is now retried for about two minutes instead of failing after three quick tries,
  once the provider has answered in that session. A provider that has never answered still
  fails fast.
- On macOS a running turn keeps the system from idle-sleeping (`caffeinate -i`), and lets it
  sleep again while a question waits for your answer. Closing the lid still sleeps the machine.

## 0.7.1 — 2026-11-18

- `/schedule <interval> <task>` repeats a prompt while the session stays open, for example
  `/schedule 30 mins check the build` or `/schedule 每隔两小时 汇总最近的提交`. The model reads
  the interval, from 1 minute to 7 days. Each run is an ordinary turn that starts only when the
  session is idle and the prompt is empty, and the next interval starts when it ends. Esc on a
  run skips it. `/schedule` lists tasks, `/schedule cancel <id>` removes one, and `/new`,
  `/resume` or exiting clears them. A task is a prompt: commands, skills and `!` lines can't be
  scheduled.

## 0.7.0 — 2026-11-18

- `/mode ultra-concise` makes replies use the fewest words that keep the meaning: no lead-ins,
  hedges or side details, while code, commands, paths and errors stay exact. Ask for detail in
  a message and that reply gives it. `/mode normal` goes back; the choice is saved as
  `[agent] mode` for later sessions, and the status line shows `concise` while it is on. Tables and
  lists are kept to a few words per cell or item. On ten questions replies came out about half
  as long.

## 0.6.97 — 2026-11-18

- After you interrupt a turn and send something else, the model is told which request it was
  working on and what its task list still had open. It does the new message first and then
  finishes the interrupted work, unless the new message drops it. Before, running a second
  skill after Esc made the model forget the first one.
- A turn started by a skill no longer ends on a short reply before any of the skill's steps
  ran, in any language. A short reply whose last clause starts a step with any English `-ing`
  verb ("On it — opening the PR.") is asked to go on, not only the verbs on a fixed list.
- The README now says up front that killi is opinionated: its tool list is fixed for a session,
  it runs commands and edits files without approval prompts, and it runs on macOS and Linux only.
  The comparisons with Claude Code and the other agents say these are different trade-offs, not
  a drop-in replacement.

## 0.6.96 — 2026-11-17

- A code block is printed flush left, with no indent of its own, and inline it goes to the
  scrollback as one row that the terminal soft-wraps. A share link, a key or a command copied
  out of the terminal used to come back broken: killi's own four-column indent rode every
  continuation row, and the wrap it did itself put a real line break in the middle of the row.

## 0.6.95 — 2026-11-16

- A model that keeps resending a tool call the repeat breaker already refused now has its turn
  stopped at the fourth identical call instead of the eighth. A session on `unisound/u2-flash`
  sent the same `mcp` call with empty `arguments` eight times: the first two got the
  `mcp needs arguments` error, and the rest were refused as repeats.

## 0.6.94 — 2026-11-16

- On Linux, `edit` and `write` work again on files carrying an SELinux label (every ordinary file
  on an Enforcing system, refused since 0.6.91); the replacement keeps the original's label. A
  file with any other extended attribute is still refused, and the error now names it.

## 0.6.93 — 2026-11-16

- killi now remembers about you across sessions and projects. `~/.killi/memory.md` holds lasting
  facts and preferences, sent after the instructions in every session's prompt; `/remember <fact>`
  saves one, `/memory` lists them and `/memory forget N` removes one, and the new `memory` tool
  lets the agent add, replace or remove an entry by its text (only the main session may change
  it; subagents and plan mode read it). It is capped at 20 entries and 4 KB so it stays cheap,
  a hand-edited file past that is cut to what fits with a startup note, changes made outside a
  session are noticed, and the agent is told never to save secrets, or what a file or web page
  told it.

## 0.6.92 — 2026-11-15

- `ask_user_question` accepts the option shapes models send — an `option` key instead of
  `label`, an object holding only its `description`, one extra array layer around the
  choices — instead of refusing the question and spending a round trip on the correction.

## 0.6.91 — 2026-11-15

- Keep completed parallel subagent reports across interruptions and mark truncated reports as failures.
- Read resumed sessions under their lock and preserve damaged logs instead of deleting them.
- Avoid stale repeat blocks after external changes and protect files against failed overwrites. Files whose links or metadata cannot be safely preserved are refused.

## 0.6.90 — 2026-11-15

- Tell subagents they cannot delegate to other subagents, including after context compaction,
  so they can work directly instead of repeatedly hitting the nested-delegation guard.

## 0.6.89 — 2026-11-15

- Retry transient connection and request timeout errors instead of treating them as invalid
  requests. Connection failures now use the existing three-attempt limit; invalid request
  construction and certificate errors still fail immediately.

## 0.6.88 — 2026-11-14

- A user message pushed while a reply's tool calls still await results now waits until
  the last result is recorded, whatever raised it — not just the repeat warnings fixed
  in 0.6.87. Providers read a message between a call and its result as a missing result;
  the history's write path now holds that line for every producer.

## 0.6.87 — 2026-11-14

- A repeat warning raised while a reply's tool calls run now waits until every result is
  recorded instead of landing between two of them. Command Code read the user message
  between a call and its result as a missing result, retried the same history ten times
  and ended the turn; the reminders now follow the batch's last result, so the history
  stays valid for every provider.

## 0.6.86 — 2026-11-14

- Running the same bash command three times in one turn, differing only in output filters
  (tail/grep/head) or redirects, now warns the model once and points it at the file holding
  an earlier run's full output instead of rerunning the command. The exact repeat breaker
  only sees identical arguments, so filter variants slipped past it and showed up as the
  same expensive command run over and over. The warning never blocks a call, and a
  successful edit clears the count, so rebuilding after a change is not churn.

## 0.6.85 — 2026-11-13

- The working row's ice cube plays a fixed set of frames now, the way Kimi's spinner does,
  instead of a swelling sea, and the icon changes every frame: water drips to a drop,
  freezes through a blue crystal into ice with snowflakes drifting past, glints, then thaws
  back to a drop, a splash and the sea. `killi update`'s progress line shows the same frames.

## 0.6.84 — 2026-11-13

- The working row's spinner is an ice cube in a swelling sea now, in every theme: the water
  rises and falls around it, and a glint skims the surface as the tide turns, once on each
  side. The snowflake is gone; `killi update`'s progress line draws the same cube.

## 0.6.83 — 2026-11-13

- The task list now stays current for every agent, not just the main interactive one. A
  subagent or a task from another session that finished its work with
  items still open or in progress was never reminded, so the screen kept showing the
  old list as still running. The stale-list and end-of-turn reminders now cover them
  too, and `todo_write` refuses a list with more than one `in_progress` item (the
  tool's own rule), leaving the previous list in place.

## 0.6.82 — 2026-11-13

- Reading or searching the same target five times in one turn, differing only in offset,
  pattern or limit, now warns the model once. The exact repeat breaker only sees identical
  arguments, so near-duplicates slipped past it and showed up as the same file being read
  over and over. The warning never blocks a call — paging a long file legitimately retunes
  it — and a successful edit clears the count, so verifying after a change is not churn.

## 0.6.81 — 2026-11-13

## 0.6.80 — 2026-11-12

- A plan whose usage limit ran out now fails at once, instead of retrying for two minutes
  before reporting the same error. The limit arrives inside the event stream, and killi
  read the error code from the wrong level of it, so the code came out empty — which is
  the one that says "try again". The code is now read wherever the provider put it, and
  a spent limit is recognised by the same words a 429 body is recognised by, so the two
  paths read one allowance the same way.

## 0.6.79 — 2026-11-12

- The task list's `… N more` row now expands on a double-click, showing every task, and a
  double-click on the expanded list folds it back to eight. On a short window the list is
  still shrunk to fit, but it keeps its `… N more` row (with the hidden count) instead of
  dropping it, so the row to double-click is always the one on screen.

## 0.6.78 — 2026-11-11

- A message typed while the agent works no longer replaces the request it interrupted.
  The tool calls it skips now say the earlier request still stands, the queued message is
  marked as adding to it (unless it says to stop or change course), and a turn whose calls
  were skipped can't end on a reply covering only the newer message: the agent is asked to
  re-check every message in the turn first. Before this, asking for a deploy and a push in
  quick succession ran only the push — the deploy's calls were skipped for the newer
  message, and the turn ended after noting the deploy never ran.

## 0.6.77 — 2026-11-11

- `/swarm` now saves what it changes: `/swarm on` and `/swarm off` write `[agent] swarm`, and
  `/swarm parallel <n>` writes `swarm_parallel` and applies it to this session's next swarm,
  so the choice survives restarts instead of only lasting until killi exits.

- `/provider zai` now asks Z.ai's `/models` endpoint and writes every GLM model it lists,
  including `glm-5.3-flash` and `glm-5.3-flashx`, instead of only `glm-5.3`; if the list call
  fails it falls back to `glm-5.3`.

- OpenCode Go's model list is now fetched with the key, so a sign-in writes the models the
  account enabled, not every model Go has, and removes models the account no longer serves;
  a failed list call fails the sign-in instead of falling back to models.dev's full catalog.

- `[models_filter.<provider>]` keeps a provider to the models you want: `include`/`exclude`
  patterns (a full alias or a model id; a trailing `*` is a prefix) decide what `/model` lists,
  what `/provider` syncs and which model a session starts on. A provider without the table
  keeps every model.

- `killi models sync [<provider>]` refreshes OpenCode Go's account list and Z.ai's `/models`
  with the keys already in the config, so a stale list is fixed without signing in again.

- The first run opens the session instead of asking about providers on the terminal. Without
  a config, killi writes the starting template and starts; if a provider's key is already in
  the environment, that model is the default. With no key the session opens anyway and shows
  the steps — `/provider` adds a provider and its key, `/model` picks it, `killi login` signs
  in to a subscription — and the first request repeats the fix instead of failing before the
  UI opens. The paste-a-key and import prompts at startup are gone, and the short-command-name
  guide waits until a model is configured; `killi import` still copies another agent's setup
  when asked.

## 0.6.76 — 2026-11-11

- An `mcp` call that names a tool but can't say what it takes is now answered with what the
  tool takes: its properties, which of them are required, and an object to copy. A model
  that omitted `arguments`, sent an empty string or malformed JSON was previously handed
  either a server error naming one missing field or a JSON parse error, with no way to tell
  what a good call looked like. A server that rejects the arguments it was sent (`-32602`)
  gets the same description appended to its error. Tools that take no arguments still run
  without them.

## 0.6.75 — 2026-11-11

- After a slash command and a space, the `/` menu now offers that command's subcommands and
  choices as it already offered `/model`'s and `/effort`'s: `/swarm` suggests `on` and `off`; `/goal`
  suggests `done` and `clear`; `/later` suggests `done`. Typing part of one fuzzy-completes
  it, and the menu closes once the subcommand (or something else) is typed, so an argument
  after it is never blocked.

## 0.6.74 — 2026-11-11

## 0.6.73 — 2026-11-10

- `killi login`, `killi logout` and the first-run configuration import list now use a
  colored ↑/↓ picker instead of numbered input. Enter confirms the highlighted choice;
  the first-run default remains a fresh config, and Esc or Ctrl+C cancels.

## 0.6.72 — 2026-11-10

- `killi card <pid>` prints what a session is and what it can be asked to do: its name,
  version, protocol, state, model, folder and branch, its skills, its input and output
  modes, and its prompt. `--json` gives the same as JSON for a script or another session
  to read. It says a session takes tasks only when that session's own status does, so a
  session on an older release isn't promised one; a headless (`-p`) session says it takes
  no questions, messages or tasks.
- Sessions can hand each other tasks. `killi send <pid> <task>` runs the task on a fresh
  agent of that session's own — its model, tools and system prompt, in a log of its own
  in that session's folder, so `killi -c` and `/resume` never offer it — and answers with
  its report; `--async` only takes the task's id back, `--after <id>`
  continues a task that ended, and `--timeout <s>` bounds it (10 minutes by default).
  `killi tasks [<pid>]` lists what the sessions have taken, `killi task <id>` shows where
  one stands and its report once it ends, `killi task <id> --follow` streams its steps as
  they happen, and `killi cancel <id>` stops one. A task that stops on something only its
  asker can answer ends `input-required`; the answer comes as a new task with `--after`.
  Two tasks run at once per session, a third is refused, and a session's tree-moving git
  stays refused while another session works in the tree. `/undo` warns before it takes a
  task's changes back with the turn's, in the session that ran the task and in any other
  session in the tree. `killi task --follow` exits non-zero when the task ends any other
  way than completed, like `killi send`, and `--timeout` takes 1 to 86400 seconds.

## 0.6.71 — 2026-11-10

- A swarm the provider limits stops instead of running every item into the same wall.
  When a member is rate-limited or its quota is spent, the items after it report
  `Not run: the provider … (subagent #N failed on it)` instead of each burning the full
  retry budget; a request also gives up once it has waited three minutes in all, and a
  subagent's retry now shows in the swarm panel and in `killi ask`.

## 0.6.70 — 2026-11-10

- Friendlier first run for users of other coding agents. Without a config, killi lists
every agent it finds on the machine and copies one's providers, models, API keys,
default model, thinking level and MCP servers on one choice, instead of asking about
each in turn. `killi import [tool] [--force]` does the same later (`--list` shows what
killi reads from and found), and `killi import-kimi` still works as an alias. Imports
now also cover Codex CLI's custom providers, Claude Code's API-key setup, and Gemini
CLI behind an OpenAI-compatible endpoint; subscription and OAuth logins are never
imported, as before.

- Linux support: killi now runs on macOS (arm64) and Linux (x64/arm64).
  `install.sh`, `scripts/release.sh` and `killi update` pick the host's binary
  (`killi-arm64`, `killi-linux-x64`, `killi-linux-arm64`), with per-platform
  SHA-256 keys in `releases/latest.toml` while the old single `sha256` keeps
  working for existing Mac clients. Clipboard, notifications, image paste and
  shrinking, and browser lookup use the Linux tools (`wl-copy`/`xclip`/`xsel`,
  `notify-send`, ImageMagick/`ffmpeg`, Chrome on `PATH`) with graceful
  fallbacks, and CI now checks clippy, tests and the release build on Ubuntu
  too. The macOS binary is unchanged in size (+16 bytes).
## 0.6.69 — 2026-11-09

- A failed turn now earns its desktop notification. Failures used to share the
  interrupted ending and stay silent; they notify whatever the duration, under a
  `Failed` headline with the error's gist. A turn stopped by the output limit or the
  repeat breaker still notifies as done, but its detail says so instead of quoting the
  model's last line.
- Every subagent ends its report with a `Status:` line — `ready`, `blocked`, `failed`
  or `waiting`, each with its reason — so the parent tells a real result from a stuck
  child without guessing from free text.
- A spent budget fails at once. Bodies carrying `budget_exceeded` join the quota words
  that skip the ten retries, like the usage-limit 429s before them.
- The prompt learned when to stop: a change that breaks its caller's expectations,
  needs a cross-module redesign, or makes no progress after repeated tries stays a
  draft with its blocker stated, instead of being forced into a result. The final
  message keeps only user-visible results with links and necessary next steps, the
  agent forwards the original request to subagents instead of rewriting it into a
  plan, and questions come one at a time.

## 0.6.68 — 2026-11-09

- A model switch no longer replays the previous model's Responses reasoning. Encrypted
  reasoning belongs to the caller that issued it: switching to another model used to send it
  back and get `400: reasoning encrypted_content was not issued to this caller`, and ChatGPT
  rejects the replayed items' output-only `status` field (`Unknown parameter: 'input[2].status'`).
  Each Responses reply now records which model issued it and only that model gets it back, with
  the internal marker and output-only fields stripped from the copy being sent — the stored
  history is untouched. Responses reasoning from older logs, which has no recorded issuer, is
  not replayed either; text and tool calls still carry over any switch.
- Every retry a request's attempts answer is kept in the session log with its attempt, the
  wait it took and the provider's reason, so a session that seemed to hang on a rate limit can
  be traced from its log even when a retry eventually succeeds — before, retries reached only
  the screen and a retry that worked left no trace at all. `scripts/sessions.py` now reports
  sessions that retried, with the backoff time and reason.

## 0.6.67 — 2026-11-08

- The repeat breaker no longer lets a model loop on the same call. An identical call

## 0.6.66 — 2026-11-08

- A tool call a provider streams without arguments no longer breaks the session. Its
  arguments become `{}` when the stream ends — every adapter, whatever the provider sent —
  instead of staying an empty string in the history, which an OpenAI-compatible API rejects
  with `400: arguments must be valid JSON` on every later request, so the session could only
  fail. Histories already carrying such a call are repaired on the copy being sent, so those
  sessions resume; what is stored stays exactly as it was.

## 0.6.64 — 2026-11-08

- A session asks to update. When a newer killi is out — checked as the session starts and
  every six hours after — it prints the changelog of every release since yours (the newest
  three in full, older ones counted) and asks "Update killi <yours> → <newer>?" right under
  the prompt, waiting until nothing is typed and no turn runs. "Update now" downloads,
  checks and installs it beside the session, which keeps working; `/exit` and `killi -c`
  continue on the new version. "Not now" or Esc isn't asked again for that version in the
  session. A failed check stays quiet. `KILLI_NO_UPDATE_CHECK=1` turns the check off.

## 0.6.63 — 2026-11-08

- Rust and TypeScript get real syntax colors in an edit's diff, and richer ones in code
  blocks: types and calls join the keywords, strings, numbers and comments that were
  already colored, along with Rust lifetimes, char and raw-string literals and
  `#[attributes]`, and TypeScript's `@decorators`. It is the same built-in line
  tokenizer as before — no LSP, no syntect, no new dependency — and the colors sit on
  the diff's own stripes and inks, in every theme. Other languages keep the colors
  they had, and their diffs stay plain for now.
- `killi update` fetches releases straight from `raw.githubusercontent.com` instead of
  through `github.com`'s redirect to it, the hop that can answer 504 while the files
  themselves are fine, and a transient 5xx, 429 or dropped connection is retried up to
  three times before the update gives up (a failed download starts over). `install.sh`
  takes the same address and retries. Older installs still update through the redirect
  once, and land on the direct address with this release.
- `killi update`'s progress is the session's working island — the snowflake and the
  gradient action word on the selection ground, with the version and the download's
  bar beside it — drawn by the same code as the session's working line. The braille
  wave spinner it used before is gone; a session and an update now say "working" the
  same way.

## 0.6.62 — 2026-11-08

- The prompt is completed as you type. When you pause for a second, or take a suggestion
  with Tab or →, the model guesses how the prompt goes on and shows up to 30 more characters
  faint after the cursor, wrapping with the text; Tab or → takes them and asks again, so a
  prompt can be built a few words at a time. Typing what it shows keeps the rest; typing
  something else drops it until the next pause. Commands, `!` shell lines, history entries
  and drafts an `@` menu is completing aren't sent, and nothing is asked while the agent
  works. Like the next-prompt suggestion it is a side request: never kept in the
  conversation, and the cached prefix still hits.

## 0.6.61 — 2026-11-08

- A new icon: a flat, rounded ice cube wearing the `>_` prompt as a face, drawn from the
  `iced-coffee` palette (sky blue, pale blue, coral and amber on deep slate), with its
  source kept as `docs/icon.svg`. The README's screenshots are redrawn on that theme —
  the slugify fix, the `/re` menu and a new `/theme` preview shot — and now come from
  `scripts/frames.py`'s scripted provider (`readme`, `slash` and `skin` scenes, with
  `--ui-theme` and a window `--frame`), so they redraw the same every time with no model
  configured. No change to the binary's behavior.

## 0.6.60 — 2026-11-08

- Six more `/theme` themes, each painted role by role from its color-hex palette for a dark
  terminal, banner gradient included: `pastel-tweencore` (pink, lavender and baby blue),
  `cappuccino` (cream, tan and rust over coffee browns), `shades-of-gray` (grays only),
  `off-white` (warm whites and ivory), `red-orange` (amber through orange to red) and
  `snow-and-ice` (white and ice cyan). A palette with no red of its own keeps the default's
  for failures, as before.
- A `/theme` preview now carries the whole screen with it: the banner still on screen is
  repainted in the highlighted theme as the selection moves, and a specimen stands above
  the prompt while the list is open — the header as the banner draws it, a swatch for every
  color's job, and one of each element the colors sit on (your message's band, finished and
  failed calls, a diff, prose and code, the task marks). Esc restores the theme the list
  opened on, banner and all.

## 0.6.59 — 2026-11-08

- The `/theme` list previews as it moves: the highlighted theme's colors apply at once, so
  each palette can be judged in place. Enter saves the previewed theme as before; Esc
  closes the list and restores the theme it opened on.

## 0.6.58 — 2026-11-08

- `/theme` switches the color theme, picked from a list or named outright (`/theme batman`,
  `/theme iced coffee`): `default` keeps killi's colors, following the terminal's dark or
  light ground as before, while `batman`, `iced-coffee` and `creamery-station` paint every
  role from their palettes — signal yellow and olive on slate, sky blue and coral, cream and
  tan — each made for a dark terminal; the banner's gradient follows suit. The pick applies
  at once and is written to `[ui] theme`, which still takes `dark` or `light` to pin the
  default's shades.

## 0.6.57 — 2026-11-08

- Command Code turns keep their reasoning summaries: the parser now stores streamed
  reasoning under the field the next request replays it from, instead of showing it and
  dropping it. The "reasoning counted but not sent" warning no longer advises the
  Responses API switch on APIs that have no such switch.
- `scripts/probe.py` probes Command Code providers on the gateway's own NDJSON API
  (`stream` and `cache`), and `scripts/sessions.py`'s cache finding ignores each
  session's first request per model, which is a miss by construction.

## 0.6.56 — 2026-11-07

- `KILLI_NO_HOOKS=1` runs a session with every hook off: no event runs anything, and the
  agent behaves as if no hooks were configured. `scripts/bench.py` measures killi that way,
  since a hook's own peak memory used to count toward killi's number.

## 0.6.55 — 2026-11-07

- `/provider` covers every API-key provider: anthropic, kimi, mimo, minimax, qwen, stepfun,
  unisound and zai join muse-code, opencode-go and command-code, each writing its provider
  with the pasted key and its models. `killi login` stays for the services that sign in.

## 0.6.54 — 2026-11-07

- Command Code subscriptions work in killi: `killi login command-code` signs in with the
  commandcode.ai account in the browser, the way the commandcode CLI does, and writes a
  `commandcode` provider with the models the subscription serves; `/provider` takes a pasted
  key instead, and a first start on one of its models offers to sign in. Requests speak the
  CLI's own API and count toward the subscription's usage.

## 0.6.53 — 2026-11-07

- Tool rows carry killi's highlight colors: the status glyph is lagoon when
  done and bold lagoon while running, bold danger on failure; a running
  call's name is lagoon too and falls back to bold when it lands. The
  shell's `$` is lagoon and the command it runs is bold like a tool name.
- Diff stripes cast twice as far toward green and red: at the old depth the
  two read as the same mud on a warm terminal ground, leaving only the
  `+`/`-` sign to tell added from removed.

## 0.6.52 — 2026-11-07

- The working row is an island: the snowflake and the action word sit on the
  selection ground, the flake is one column turning in place (its glints are
  gone), two sparkles cross the word against each other, and the turn's
  output token count beside it grows as text streams — an estimate marked
  `~` until each request's real usage lands.

## 0.6.51 — 2026-11-07

- The working row sparkles: the snowflake is bolder and stays one shape as it
  turns, its glints twinkle in turn, and a highlight travels across the action
  word while killi works.

## 0.6.50 — 2026-11-07

- grep, glob and read are faster. grep no longer allocates a String per line when
  scanning; glob stats only the files that match the pattern instead of every
  entry; read decodes valid UTF-8 without copying and reuses a scratch buffer
  for line formatting. Measured on a 108 MB corpus: glob 3×, grep full scan
  ~12%.

## 0.6.49 — 2026-11-07

- Code blocks no longer carry the `▏` gutter into the terminal: they are
  indented four spaces instead, so selecting and copying a command pastes
  only the command with no leading `│`/`▏` to clean up. Syntax colors and
  the language label stay as they were.

## 0.6.48 — 2026-11-06

- Resuming a session no longer loses its recap: the last shown recap is kept in the
  session log and shown again after the replay, without asking the model a second
  time. Switching sessions with `/new` or `/resume` also drops a recap that was
  still on its way, so it never lands in the wrong conversation.

## 0.6.47 — 2026-11-06

- A 429 whose body says the plan's usage cap ran out in Chinese (`用量上限`) now
  fails at once instead of retrying for minutes: the quota classifier only knew
  the English wording.

## 0.6.46 — 2026-11-06

- Interrupting a swarm no longer loses its progress: finished members' reports are kept,
  and each unfinished item points at its partial log in the session folder, so the retry
  continues from it instead of starting the whole swarm over. A member a provider error
  fails keeps the same pointer, the retry note says to rerun only the failed items, and
  a session resumed after dying mid-swarm rebuilds the same partial report.

## 0.6.45 — 2026-11-05

- Ctrl+S during a swarm no longer kills the subagents at once: the first press queues
  the message for the next step while the swarm keeps running, and a second press
  interrupts it to send now.

## 0.6.44 — 2026-11-05

- Typing `!` changes the prompt to a shell indicator and shows whether Enter opens an
  interactive shell or runs the command locally. The hint also reflects when the agent is busy.

## 0.6.43 — 2026-11-05

- `!` runs a shell command without involving the model: `!ls` prints its output under a `$` row like a bash tool call, with the full output behind Ctrl+O, and a bare `!` opens the user's shell in the working directory — `exit` returns to killi. While the agent works, `!cmd` runs at once; a bare `!` waits for the turn to end.

## 0.6.42 — 2026-11-05

- Links in the conversation are clickable: a `[label](https://…)` the model prints now
  carries an OSC 8 hyperlink, so Cmd-click opens it in Terminal, iTerm2, Ghostty, WezTerm
  and VS Code. The address still shows beside the label, and terminals without hyperlink
  support look exactly as before.

## 0.6.41 — 2026-11-04

- A skill's declared sub-commands are skills in their own right. Impeccable's `polish`,
  `distill`, `clarify` and the rest of its Commands table (and `command-metadata.json`) now
  appear in the prompt's skill names and the slash menu, answer the `skill` tool by name
  (also as `impeccable/polish`), and load the parent `SKILL.md` with the command's playbook
  appended — no need to pin each one into a standalone folder first. A standalone skill of
  the same name still wins.

## 0.6.40 — 2026-11-04

- `task_output` now marks a background command's nonzero exit or signal as a failure in the
  terminal and session log, matching foreground `bash`.

## 0.6.39 — 2026-11-03

- A short reply that ends by saying what comes next ("Let me ground those numbers.",
  "Checking web-core #1601.") with no tool call after it no longer ends the turn and leaves
  you to type `continue`. killi reminds the model once to do what it announced or answer in a
  sentence, the way it already does for a reply that ends on a colon. "Let me know…" and
  longer answers are left alone.

## 0.6.38 — 2026-11-03

- `fetch_url` renders pages that need JavaScript and takes screenshots with Moli when it is
  installed (`KILLI_MOLI`, `~/.local/bin/moli`, or `moli` on `PATH`), falling back to headless
  Chrome, Chromium, Edge or Brave as before. killi bundles no browser either way.

## 0.6.37 — 2026-11-02

- After a turn ends, the model suggests what to ask next: the empty prompt shows the
  suggestion as its placeholder, and Tab or → puts it in the prompt.

## 0.6.36 — 2026-11-02

- The snowflake loading icon is now three columns wide and moves more slowly: the flake
  rotates through its variants at a quarter of the pace, glints flow around it, its light
  waxes and wanes over a longer cycle, and the action word fades in more gently.

- The working indicator is now a small snowflake turning through its variants in the logo's
  gradient, with the action or snapshot word, the elapsed time and the interrupt hint on one
  line instead of the full-width rainbow wave.

## 0.6.34 — 2026-11-02

- The working indicator's wave now spans the full terminal width, in a rainbow gradient that
  turns as it rolls, with the action or snapshot word on its own row beneath it.

## 0.6.33 — 2026-11-01

- Dragging a selection in a long prompt keeps the viewport stable and scrolls gradually at
  its edges, preserving the selection across more than one screen.

## 0.6.32 — 2026-11-01

- Plan mode no longer refuses a read-only pipeline for opening with `cd <dir> &&`, and its
  refusal names the segment it stopped at. `agent_swarm` sent `items` as a string now hears
  that, instead of being told it sent too few items.

## 0.6.31 — 2026-10-31

- Skill and MCP installers can find killi. `install.sh` now creates `~/.killi`, the folder
  `npx skills` and `add-mcp` look for, and the README says which shared folders killi reads
  (`.agents/skills`, `.mcp.json`, `~/.killi/mcp.json`), so installs for other agents that use
  them reach killi. Global skill installs: `npx skills add <repo> -g -a pi`.

## 0.6.30 — 2026-10-31

- The backup model (`/backup-model`) now takes over whenever the primary keeps failing, not
  only on a 429 rate limit: after the retries, any 4xx or 5xx (a spent quota, a rejected key
  or request, a server error), an unreachable provider or an unusable response switches the
  session — or the subagent — to it and the turn carries on. A full context and rejected
  images still don't: compaction and stripping the images fix those on the same model.

## 0.6.29 — 2026-10-31

- The key pasted into `/provider` takes effect when you press Enter. Since 0.6.24 it waited
  for the next message: the screen showed `(set)` and nothing was written until something
  else was sent. A typed last answer to `/web-search-config` (a Tavily key, a SearXNG key)
  had the same delay.
- `/provider muse-code` repairs a `meta` provider the config already has. It used to keep
  that provider's table as it was and only replace the key, so a provider written by hand,
  copied from another machine or imported never got `tool_names` and Meta kept answering
  `client_attestation_denied`. Now the provider gets the preset's `type`, `base_url` and
  `tool_names`, along with the key, and keeps everything else: its custom headers, comments,
  and its own tool-name mappings beside the preset's. killi says which fields it set, and a
  session already on that provider uses the change from its next request. `/provider
  opencode-go` and `killi login opencode-go` repair OpenCode Go's provider the same way.
- `killi login muse-code` does what `/provider muse-code` does, so a machine with no model to
  start on yet can begin on Muse Code. On a machine without a config it writes one that starts
  on muse wonder. `killi logout muse-code` takes the key out.

## 0.6.28 — 2026-10-31

- Esc before the model's reply begins takes the message back: it returns to the prompt with
  anything queued behind it, the conversation shows no trace of it, and the model never sees
  it. Until then the sent message waits in the live area. Once anything of the turn is printed
  (a reply line, a tool call, a retry, a notice), Esc interrupts as before.
- The prompt has a selection: Shift with the arrows, Home and End selects, with Alt or Ctrl by
  words; typing or a paste replaces it, Backspace deletes it, and Ctrl+C copies it. In
  fullscreen mode the mouse selects in the prompt as in the conversation: a drag, a
  double-click for a word, a triple-click for a row, copied on release. Cmd+A, Cmd+C and Cmd+X
  work in terminals that pass Cmd keys to the program.

## 0.6.27 — 2026-10-30

- A malformed `edits` argument now tells the model to send a list of
  `{old_string, new_string}` objects, and an overlap error says at which line.
- `scripts/sessions.py` no longer flags tree-moving git commands the peer guard
  refused or that ran in another worktree.

## 0.6.26 — 2026-10-30

- The start-up banner no longer lists the other sessions working in the same
  repository; `/sessions` still does.

## 0.6.25 — 2026-10-30

- The slash menu's fuzzy match also takes a query whose two halves are swapped: `/resolvere`
  finds `review-resolve`. These matches rank after the in-order ones, and each half needs at
  least two characters. The `@` file menu and argument menus share the matcher.

## 0.6.24 — 2026-10-30

- `/provider` adds a provider from a preset: `/provider muse-code` writes Meta's Muse
  Code — its API key pasted unseen, the Responses API, both muse wonder models — and
  `/provider opencode-go` does what `killi login opencode-go` does, which still works on
  its own. `/provider` alone lists the presets, marking those already signed in. The
  config is re-read as it lands, so `/model` offers the new models at once.
- A provider can map the tool names its API refuses, as `tool_names = { bash =
  "run_command", web_search = "search_web" }` under `[providers.<name>]`: every protocol
  killi speaks sends the mapped names and reads replies back under killi's, while the
  session keeps killi's names in its history. Meta began
  answering a Muse Code subscription's requests with `client_attestation_denied` whenever
  the tools carry another client's names (`bash`, `shell`, `web_search`, `search`), which
  had broken the `meta` provider; the `/provider muse-code` preset ships with the mapping.

## 0.6.23 — 2026-10-30

- A rate limit inside a swarm no longer loses the swarm's work: a subagent the provider
  rate-limits falls back to the session's backup model and finishes its item, so the
  swarm's report still holds every item's report and the model that takes over doesn't
  run the swarm again. The session keeps its own model; only that subagent moves.
- `/backup-model` is a global setting now: the pick is written to `backup_model` in
  `~/.killi/config.toml`, and every session — new, `/new`, or resumed — starts with it as
  the model a 429 rate limit (that outlasts the primary's retries) switches to.
  `/backup-model none` takes the key out for every session too. The pick is no longer kept
  in the session's log; `backup` records from older logs are ignored on resume.

## 0.6.22 — 2026-10-30

- The snapshot spinner no longer types out a Chinese line one character at a time: while
  the turn's opening snapshot runs, the working row holds one whole Renaissance word —
  `chiaroscuro`, `contrapposto`, `illuminating`, `perspective` — with the logo's gradient
  flowing through it, moving to the next word each turn (every ten seconds only if a
  snapshot ever runs that long).
- `/goal [<text>|done|clear]` sets one session goal the session can't end until it is
  done or cleared. The model hears it as an appended reminder (like plan/swarm mode,
  so the prompt and tool list stay fixed), breaks it into `todo_write` items, and
  doesn't claim it done until every part is verified. `/exit`, `/new`, `/resume` and
  the Ctrl+C/Ctrl+D exits refuse while it stands, naming the goal; `/goal done`
  confirms it is 100% done, `/goal clear [reason]` drops it when it is truly
  impossible or no longer wanted. The goal is kept in the session log, so `killi -r`
  and in-process `/resume` restore it.

## 0.6.21 — 2026-10-29

- Thinking effort is per model now, not one global pick. The `[thinking] effort` key — which
  the starting config wrote as `high`, so every new session reasoned at high whatever the
  model offered or you had picked — is gone: a model starts at its own `default_effort`, else
  the middle of its `support_efforts`, else the provider's default. `/effort` saves the pick
  as that model's `default_effort` in `~/.killi/config.toml`, so the next session on the model
  — new, `-m` or a `/model` switch — starts where you left it, and other models keep their own
  level. `~/.killi/last-model.json` remembers only the model; a resumed session still runs on
  the effort its log last recorded. Imports (Kimi Code, pi, omp) put the imported level on the
  default model instead of a global key.

## 0.6.20 — 2026-10-29
- One prompt can now load several skills: after the first `/skill request`, another
  `/skill` on a new line — or right after the space autocomplete fills — becomes its own
  block with its own request instead of staying plain text. A slash word only counts when
  the whole word names a skill, so paths like `src/pdf` stay text. Replay and compaction
  show such a prompt as the `/skill` lines that started it.

## 0.6.19 — 2026-10-29
- Picking SearXNG in `/web-search-config` with no instance configured now offers to start
  one with Docker: killi writes a minimal `~/.killi/searxng/settings.yml` (the image's
  defaults, the json format `web_search` reads, no limiter) and runs the container on
  localhost:8888, restarting it on later picks and reusing anything already answering on
  the port. Nothing is bundled — the binary is unchanged — the image (~380 MB) and the
  container's memory stay in Docker; a failure falls back to asking for a URL.

## 0.6.18 — 2026-10-28

- Triple-clicking in the fullscreen conversation selects the whole row, copied on release,
  and further clicks keep it; double-clicking selects the word under the pointer instead of
  the selection being lost, since killi's own mouse handling (1002 reports) counts presses
  itself rather than seeing the terminal's native double-click.
## 0.6.17 — 2026-10-28

- Double-clicking a word in the fullscreen conversation now selects that word (copied on
  release, like a drag) instead of the selection being lost: killi's own mouse handling sees
  a second press on the same point, not the terminal's native double-click.
## 0.6.16 — 2026-10-28

- Failed multi-line edits now point to the first differing line of the closest matching
  block and show the file's line, instead of only naming where the block begins.

## 0.6.15 — 2026-10-28

- A reply that ends on a colon with no tool call after it ("Digging into why:") no
  longer ends the turn and waits for `continue`: killi reminds the model once to do
  what it announced or answer in a sentence. Also covers `-p` and subagents.

## 0.6.14 — 2026-10-28

- Inline the pid in temp-dir format strings (`test_temp.rs` and the `later.rs` test),
  matching the inline-args style the files already use.

## 0.6.13 — 2026-10-28

- Entire checkpoints now work with killi itself: sessions fire `SessionEnd` hooks on
  exit (only if a turn ran), and the `update-config` skill documents the seven-hook
  wiring, since `entire agent add` has no killi entry but killi speaks Claude Code's
  hook protocol.

## 0.6.12 — 2026-10-28

- Fixed a flaky session-lock test: after a session ends, the lock's release is
  awaited instead of assumed instant, since another test forking at that
  moment can pin the lock past the drop.

## 0.6.11 — 2026-10-28

- While a turn's opening snapshot runs, the wave's word no longer cycles through
  Chinese words; it types out one warm line (给这一刻留个影...) a character at a
  time, 0.4s apart, dots last.

## 0.6.10 — 2026-10-28

- A `/` command or skill typed in full sends on the first Enter, also while the
  agent works: the completion menu no longer stays open over a complete name
  (like the `@` menu over a fully typed path) and swallow the key.

## 0.6.9 — 2026-10-27

- Scripts only: `sessions.py` reports cache-miss streaks (3+ uncached requests
  on a growing prompt), a per-version table, a `[vX]` tag on every finding, no
  longer flags read-only `git stash list|show`, and counts refusals from the
  peer guard; `probe.py cache` retries a 429 and can end "inconclusive".

## 0.6.8 — 2026-10-27

- While another killi session works in the same git work tree, tree-moving git
  commands (`checkout`, `switch`, `restore`, `reset`, `clean`, and `stash` other
  than `stash list`/`show`) are refused instead of run: use a separate git
  worktree or run the command yourself. Subagents are guarded too; `[agent]
  peers = false` turns the guard off.
- A usage record whose reasoning was billed but not kept now carries
  `reasoning_seen`: the field the stream used for reasoning (present but empty)
  and any delta fields the provider sent that killi doesn't read. The one-time
  warning says which case it was, and `scripts/sessions.py` splits lost turns
  into the three cases per model.
- While the agent works, the slash menu offers skills again: picking one and
  sending it queues the skill's expanded prompt for the agent's next step, with
  `/name args` shown in the queue like a typed message.

## 0.6.7 — 2026-10-27

- Fullscreen mode selects its own text now: a drag across the conversation
  highlights it in reverse video and letting go copies it, across scrolled
  pages and while the agent works. A drag held at the edge scrolls on its
  own. Needs a terminal that reports drags; Kil's half (forwarding them,
  Shift+drag staying native) follows in Kil 0.0.19.

## 0.6.6 — 2026-10-27

- The `osascript` notification fallback is plain again: wrapping it in
  `tell application id ...` never transferred ownership (`display notification`
  is a Standard Addition, so the banner belonged to Script Editor either way —
  verified). A session started before this update still runs the old code in
  memory, so restart it to get Kil's own notifications.

## 0.6.5 — 2026-10-27

- While a question waits, ← walks back over this turn's answered questions (and →
  forward again to the waiting one), showing each question with the answer given.
  Changing an earlier answer records a correction that rides with the waiting
  question's answer, so the model hears both; Esc on a revisited question just
  returns. Only model questions take part, not plan approval or config flows.
- The working rows' elapsed time and `Esc to interrupt` now start at the left edge,
  aligned with the braille wave instead of indented under the action word. While a
  turn's opening snapshot runs, the wave's word cycles through Chinese words
  (结印、封存、留影、藏锋、掠影、蓄势, 0.8s each) instead of the internal `snapshot…`.

## 0.6.4 — 2026-10-27

- Notifications in Kil are always Kil's own, never Script Editor's. killi no longer checks
  Kil's version before sending the terminal notification: a Kil pane outlives the app, and its
  shell keeps the `TERM_PROGRAM_VERSION` it started with, so a pane from before Kil 0.0.11
  sent every notification through `osascript` (whose notifications open Script Editor when
  clicked) even on a current Kil.

## 0.6.3 — 2026-10-27

- The working rows name the turn's action instead of the `killi` wordmark: the braille wave
  is unchanged, then `thinking`, `writing`, `working` and the like fade in letter by letter,
  with what the turn is doing after the word in plain text. The elapsed time and
  `Esc to interrupt` sit on their own row under the action word. The separate
  `∴ thinking` row is gone; its first sentence moved onto the action row.

## 0.6.2 — 2026-10-27

- The task list no longer stays at `0/8` through a long turn: when 10 tool calls go by with
  an item open and no `todo_write`, the model is reminded mid-turn which item still shows as
  current, not only when the turn ends. A reply ending in a full-width `？` now counts as a
  question too, so a Chinese reply that asks the user something isn't re-prompted about its
  open items.

## 0.6.1 — 2026-10-27

- `ask_user_question` options wrap onto as many rows as they need instead of being cut
  with an ellipsis when the window is too narrow to show them in one line.

## 0.6.0 — 2026-10-27

- A structure-only release: every source file is back under about 500 lines (the TUI had
  grown to 5,727) by splitting the big modules along their seams and moving each module's
  tests to its own `<module>/tests.rs`. Pure moves behind unchanged paths — no behavior
  changed and the test suite is identical.

## 0.5.2 — 2026-10-26

- `/backup-model <alias>` sets this session's fallback: when the primary model exhausts its
  retries on a 429 rate limit (not a spent quota, which resets on its own), the session switches
  to the backup and carries the conversation on. The pick lives in the session's log — a resumed
  session keeps it, a new one starts without it. `/backup-model none` clears it; the status line
  shows `backup <alias>` while one is set.

## 0.5.1 — 2026-10-27

- Interrupting a swarm no longer throws away the subagents that already finished: their
  reports are recorded as the swarm's result, marked per item, so the next prompt only
  re-runs the items that never finished instead of re-spending the whole swarm's tokens.
- Up and Down arrows in the prompt now move between the rows you see, including a long
  prompt that wraps across them, instead of jumping to history recall; history still
  comes back from the first row and the draft returns from the last.

## 0.5.0 — 2026-10-27

- Error hints now follow the error's kind and status instead of digits inside its text: a
  "prompt is too long: 214013 tokens" overflow no longer suggests checking your API key,
  and a Bedrock-style throttle no longer triggers a needless compaction. Transport errors
  keep their underlying cause, and unfixable ones (bad URL, TLS failure) fail at once
  instead of retrying for minutes. A response that isn't an event stream fails on the first
  attempt and shows its body.
- A rejected image no longer wedges the session. `read`, paste and drop check the file's
  magic bytes against its type (a Git LFS pointer now says so instead of failing later);
  switching to a text-only model replaces images with a short placeholder; and if a
  provider still rejects one, killi strips the images once, records the rewrite in the log,
  and retries the turn.
- Tool results the tools already bounded now reach the model whole instead of being cut to
  about 5 KB, so `read`'s "continue at offset N" hint points at the right place again.
  `grep` names the files it skipped for being over 10 MB instead of saying "No matches",
  and `edit` refuses a file that isn't valid UTF-8 instead of rewriting bytes it can't show.
- Compaction can't storm anymore: after a compaction it waits for the context to grow by a
  fifth of the limit before compacting again, a fresh subagent inherits its parent's
  estimate instead of compacting on step one, and `/model` puts the whole existing
  conversation back into the estimate.
- A terminal closed during startup no longer leaves killi spinning at 100% CPU ignoring
  signals; SIGHUP/SIGTERM are handled on their own thread and the startup read checks the
  terminal is still there first.
- Untrusted text (model replies, tool output, todos, questions, peer messages) can no longer
  drive the terminal: escape sequences are stripped and tabs expanded before styling. Tabs
  in the prompt lay out correctly, multi-line questions wrap instead of staircasing, and
  `/name` followed by a non-breaking or ideographic space no longer panics.
- A retry ends the partial reply cleanly: the discarded fragment is committed as its own
  block in the conversation and in `-p` output, and notices print after it instead of being
  glued onto its last line. An unclosed code fence no longer inverts code/prose styling for
  the rest of the session.
- A session owns its log: opening a log another live session is writing fails with "session
  is in use" instead of interleaving two conversations into an unresumable file. `-c`
  picks the newest log that isn't locked, the `/resume` picker marks running sessions and
  refuses them, and two sessions started in the same second no longer collide. A resumed
  session can start subagents again.
- In-place config edits (the key guide, `/web-search-config`, `/model`'s save) no longer eat
  the next provider's key: headers with comments or spaces are matched, `[x]` lines inside
  the `[prompt] system` block are left alone, every edit is re-parsed before writing, and
  writes are atomic (temp file, sync, rename) so concurrent sessions can't tear them.
- `/undo` stays available after a failed snapshot (the turn gets a notice instead of disarming
  undo), a failed undo keeps its snapshot so a retry undoes one turn, restores only touch
  changed files, and sessions no longer share one git index.
- A message typed during a turn that ends in an error is no longer silently carried into the
  next conversation: it comes back into the prompt with "Your queued message wasn't sent;
  it's back in the prompt." And `/undo` now tells the model what changed (the prompt it
  restores and the files, capped at 30) instead of "The user interrupted your previous
  turn", and never reaches across `/new` or `/resume`.
- Plan mode now holds on the harness side: MCP tool calls are blocked (listing stays allowed),
  writers hiding behind read-only names (`sort -o`, `git branch -D`, `cargo clippy --fix`,
  …) are refused, a subagent started in plan mode hears it first, and a resumed log keeps
  the mode it ended in.
- Hooks run around `agent` and `agent_swarm` calls too; a hook that blocks one says which
  call it stopped. The interrupted, MCP and instruction notes are only taken after the
  prompt-submit hook passes, and a hook that times out stays fail-open with one notice.
- Small truth-telling fixes: length continuations keep the whole reply (subagent reports and
  `--json` no longer lose their beginning); the open-todos nudge stays quiet when the reply
  ends with a question; recovery marks an interrupted tool result; nested `AGENTS.md`
  discovery follows bash's `cwd`; compaction runs before steered messages are pushed; and the
  compaction summary says a `/name …` request ran a skill whose text isn't kept.
- Tool edges: numbers sent as strings work (`read` offset/limit, `bash` timeout,
  `task_output` wait); `mcp` arguments given as a JSON string are parsed; long `fetch_url`
  text spills to a file; `summary` only strips the working directory at a `/` boundary;
  MCP images that can't attach show as `[image omitted: …]`, never raw base64; `later`
  results are numbered and `done` names the item it removed.
- `/new` and `/resume` share one reset (queue, todos, totals, peer notes, snapshots, meter),
  so stale todos and totals no longer leak across conversations. `/compact` updates the
  context meter and refuses an empty session like `/recap` (as does `/btw`); a `/swarm off`
  typed mid-turn sticks; no desktop notification follows a turn ended with Esc.
- `/web-search-config` survives `/new`, `/reload` and `/resume`, and `/reload` says which
  settings apply at the next start instead. First-run guides can be cancelled: Ctrl+C works
  and an EOF answer counts as "no" without writing anything.
- Every error display goes through `gist`, non-JSON error pages show their title or first
  line, and hints come from the error's kind. The live area sheds the task list before the
  running call; "Shift+Enter" is only advertised when the kitty protocol is active
  (Ctrl+J otherwise); at 60 columns the status line keeps the context figure; Ctrl+L
  resets the inline scroll; `/effort` mid-turn offers the menu levels; a dismissed question
  is no longer a red error; wrapped code keeps its gutter; Ctrl+S keeps typed `@file`
  text; an apostrophe before `@file` no longer eats the attachment; secret answers stay out
  of history.
- `/prune` skips sessions that are still running. A log torn mid-line gets its newline on
  open, bad-UTF-8 lines are skipped per line with a notice of how many, and a tool call left
  without a result gets a placeholder on load. Session logs are 0600 in 0700 folders, as are
  snapshot repos.
- A message from another session can no longer break out of its "not from the user" frame,
  and `@file` contents or tool output containing `</file>` or `<system-reminder>` read as
  text instead of borrowing killi's authority. The MCP broker only takes orders from its
  own user, over a socket in a 0700 folder. OpenCode Go drops models whose URLs leave
  `https://opencode.ai/inference/go/`, provider keys no longer appear in debug output, and
  a project that wants commands started at launch asks once per repository (remembered by
  repo path plus a hash of the commands) instead of just running them.
- The snapshot before a prompt no longer freezes the keys and spinner: it runs on a
  background thread ("snapshot…" in the live area) while the first request is already
  going, and the first tool call waits for it. The branch name refreshes at most every few
  seconds off the main thread, the `@` menu reuses its filter per query, and resuming or
  continuing parses the chosen log once instead of up to four times.
- Kills leave nothing behind: every child process group (shell commands, hooks, MCP
  servers, the browser, `pdftotext`) is covered by one registry, and a panic writes a
  `crash` line to the session log before the terminal is restored. Updates time out, cap
  at 64 MB, and prove their version before replacing the binary. The lock file is refreshed
  (no more yanked `tokio`), releases refuse a dirty tree or a missing changelog entry, and
  the test suite no longer touches the network, leaves no folders behind, and passes three
  runs in a row.
- Whitespace-only assistant text is no longer sent to Anthropic (it rejects it), a
  Responses refusal ends the turn instead of an empty reply, and a server named twice in
  eager MCP starts once.

## 0.4.20 — 2026-10-26

- A running swarm's panel has a blank row above it, so the lines its finished subagents left
  in the conversation no longer run into the panel's own rows.

## 0.4.19 — 2026-10-26

- A recap is no longer cut mid-sentence with `…`: it may run to 160 characters (the model is
  still asked for 100), and a longer one keeps the whole sentences that fit.

## 0.4.18 — 2026-10-26

- A resumed session shows a skill run as the `/name request` that started it, not the skill's
  whole text: in the replay, the banner, `/resume`'s note, the session list and the prompt
  history. The files a prompt named with `@` are left out the same way. A compaction keeps that
  short form of each request too, so a long skill no longer cuts the user's request out of the
  summary.

## 0.4.17 — 2026-10-26

- **Sessions know about each other.** Every killi on the machine is listed in `~/.killi/live`
  (a file it holds locked, so one that crashed drops out). The banner names the sessions working
  in the same repository, `/sessions` lists them all, and the agent is told once when one starts
  or stops in its repository: to leave changes it didn't make alone and to switch branches in a
  worktree. `killi sessions [<pid>]` shows what each is doing; `killi ask <pid> "…"` has
  another session's model answer from its conversation, the way `/btw` does, without keeping
  it; `killi tell <pid> "…"` leaves it a message, marked as not from the user, for its next
  step or its next prompt. No new tool and no change to the system prompt, so the cache holds.
  `[agent] peers = false` opts out. About 130 KB of binary.
- `/undo` says when another session in the repository worked since the snapshot, since undo
  would put its files back too; `/undo` again goes ahead. A snapshot that meets another
  session's `index.lock` waits for it instead of turning undo off for the session.
- After a compaction the agent is told again that plan mode or swarm mode is on. Before, the
  compaction summarized the reminder away and nothing said it again.

## 0.4.16 — 2026-10-26

- **`killi login` asks which subscription to sign in to**, or takes its name: `killi login
  chatgpt` or `killi login opencode-go`. `killi logout` lists the ones killi is signed in to.
- **OpenCode Go.** `killi login opencode-go` takes the API key from the OpenCode Console (or
  `$OPENCODE_API_KEY`) and adds Go's models to the config, each on the API it answers on: Chat
  Completions, Responses or Anthropic Messages, with the limits and inputs models.dev lists.
  Models on Gemini's API are left out. A model can now set its own `base_url`, and a provider's
  `session_header` sends the session's ID on each request (`x-opencode-session` for Go, which
  routes and caches by it). Every request names killi in its user agent.

## 0.4.15 — 2026-10-26

- **Use your ChatGPT plan instead of an API key.** `killi login` signs in with ChatGPT in the
  browser, through OpenAI's Sign in with ChatGPT for open-source tools: killi registers as your
  own client, keeps the credentials in `~/.killi/chatgpt.json` (owner-only), and adds a
  `type = "chatgpt"` provider with your plan's models to the config. Requests go to
  `api.openai.com/v1/responses` on the plan; the hourly token is refreshed five minutes early
  and after a 401, under a lock so several killi processes never spend the same rotating
  refresh token. A spent plan says so with a link to ChatGPT's usage settings, and `killi
  logout` ends the session. Starting on a ChatGPT model without a sign-in offers one. About
  82 KB of binary and 0.1 MB of peak memory.

## 0.4.14 — 2026-10-26

- **Claude behind an OpenAI-compatible gateway can use its prompt cache.** Bedrock caches
  only what a request marks, so such a model was billed for its whole prompt on every turn
  (0% cached over 71 turns in the logs). `cache_control = true` on a `[models]` entry marks the
  system message and the newest message of each Chat Completions request; the stored history
  is left as it is. Measured through the SPH gateway: a second request read 8,898 of 8,909
  tokens from the cache at a tenth of the cost.

## 0.4.13 — 2026-10-25

- **A swarm is one live panel, not a scroll of subagent calls.** While `agent_swarm` runs, the
  live area shows a header with a progress meter and the counts (`3/40 done · 8 running · 29
  queued`), then a row per subagent in item order: its item, how long it has run, its calls so far
  and what it is doing now. A swarm too big to list shows a strip of one mark per subagent
  (`✓ ◐ ○ ✗`) and rows for the ones working. The subagents' calls no longer print a line each;
  a subagent that ends leaves one (`↳ ✓ pr-1581 · 3m02s · 12 calls`).
- **Swarm mode is on by default.** The agent is told to split work across `agent_swarm`
  subagents from the first prompt of every session, when the task splits into independent
  parts; a small or single-part task is done directly (the reminder used to tell it to say why
  it needed no subagents and wait). `[agent] swarm = false` starts sessions with it off;
  `/swarm on|off` still switches it.
- **The desktop notification says what happened.** A finished turn no longer posts a bare
  "Done": the headline carries the outcome and how long the turn took, and under it the
  first line of the reply (or the reason it stopped). A question waiting for an answer
  names the question. In Kil, which shows the notification itself, Kil adds the tab and
  folder; clicking it goes to the pane. (Kil before 0.0.18 could report an old version
  from its long-lived session server, sending killi down the `osascript` path whose
  notifications opened Script Editor; Kil 0.0.18 fixed the server's version stamp.)

## 0.4.12 — 2026-10-25

- **Whether billed reasoning was kept is recorded with each request's usage.** One
  dialect-agnostic verdict — reasoning text or structured items, whichever the provider
  sent — now rides on the `usage` log entry itself, so a provider that starts hiding
  reasoning on one API shows up as a falling kept-rate in `scripts/sessions.py` instead of
  having to be reconstructed from dialect field names.

## 0.4.11 — 2026-10-25

- **A failed edit points at the closest line.** `edit` failed 8% of the time in the newest
  sessions, mostly on a stale `old_string` in a long multi-file session. When nothing matches,
  the error now names the line nearest the first line of what was looked for, so the model's
  next step is a targeted read instead of a blind one; an unrelated file gets no hint.
- **The session log says which binary and model produced each number, and why a compaction
  fired.** The `session` entry records the killi version and the model's context window,
  each `usage` the model it ran on, each tool result the tool's name, and each real
  compaction its cause: billed context, estimated suffix, limit, reserve and the summary's
  size, taken before the summary request overwrites them. `scripts/sessions.py` reads all of
  it and flags a session that compacts three or more times.

## 0.4.10 — 2026-10-25

- **Drag a file into the prompt.** A file dropped on the terminal arrives as a paste of its
  path; killi now reads it as one. An image (png, jpg, gif, webp) is attached as `[Image #N]`,
  the way Ctrl+V attaches the clipboard's, and any other file is named as `@path`, so its
  contents go to the model with the message. A path with spaces works for `@` now too, written
  `@my\ notes.txt` as a shell would, by the drop and by the `@` menu. Terminal.app and iTerm2
  deliver drops this way today; Kil doesn't forward a drop to its pty yet.

## 0.4.9 — 2026-10-25

- **Compaction scales with the model's context window, and a summary no longer carries a pasted
  skill forever.** The limit was a flat 256000 tokens for every model — after the output
  reserve, a 1M-window conversation compacted at 128k, an eighth of what it paid for. It now
  aims at 60% of the window by default (`[agent] compact_at` still overrides, and 85% of the
  window stays the ceiling), and the reserve for one reply is capped at a quarter of the
  limit instead of the model's whole output cap, which the per-request output cap already
  fits into the window. A scholar-daily session that compacted 45 times showed the other
  floor: prompt 1 embedded a whole skill, and the verbatim `<user-requests>` section carried
  its ~4.5k tokens into every summary, keeping the fresh context near the trigger. Each kept
  prompt is now cut at 4000 characters, and the summary instruction asks for under ~1500
  tokens with no command transcripts.

## 0.4.8 — 2026-10-24

- **Reading a screenshot no longer compacts the conversation.** The compaction estimate
  counted an inline image's base64 as text: a 300 KB screenshot came to 200k estimated
  tokens for about 1.5k billed, so an 8k-token conversation was compacted after every
  `read` of an image, and with MiniMax the summary came back empty and the turn ended in
  `the model returned an empty summary`. An image now counts as a fixed 2k-token reserve,
  as the output cap already did. A proactive compaction that fails is a notice and the turn
  goes on, since the request may still fit and an overflow compacts the reduced history on
  the way back; an empty summary says what the model did instead (called tools, or only
  reasoned) and leaves a `warn` record in the session log.

## 0.4.7 — 2026-10-24

- **`web_search` falls back when its service fails, and `fetch_url` says what went wrong.**
  A transient failure (429, 5xx, network) is retried once, then `web_search` tries any
  other source the `[search]` table already makes usable — a `url` instance beside a
  keyed provider, Brave's public page last — and names every failure when none answer,
  instead of leaving the model to guess addresses. `fetch_url` expands the error's cause
  chain: an unresolvable domain says the host is likely invented and not to retry spelling
  variants, an error page is named by its `<title>` instead of raw HTML, a short page
  (home, index) appends its own links so the next address comes from the page, and a PDF
  is read as text through `pdftotext` (poppler) when installed, with a clear error when
  it is not or the PDF has no extractable text.

## 0.4.6 — 2026-10-24

- **`web_search` can ask a SearXNG instance, and `/web-search-config` sets the service up.**
  `[search]` gains `"searxng"` as a provider and a `url`: killi asks
  `{url}/search?q=…&format=json`, with an optional `api_key` sent as a bearer token, so the
  instance must enable the json format. `/web-search-config` lists the services — brave, an
  API key or its public results page; tavily, an API key; searxng, self-hosted, with the
  docker command and the settings.yml change printed — then asks for the URL (prefilled with
  `http://localhost:8888`) and the key, masked in the transcript. The pick is written into
  `~/.killi/config.toml` in place and applies to the running session without starting the
  prompt cache over. `/web-search-config <service>` skips the list.

## 0.4.5 — 2026-10-24

- **`@` names a file.** Type `@` at the start of a word and a menu offers the workspace's
  files and folders, fuzzy-ranked like the slash menu (`@tuimod` finds `src/tui/mod.rs`);
  Tab or Enter inserts `@path`, a folder as `@folder/` to keep typing in it. The listing
  honors `.gitignore` and is read afresh each time an `@` is typed. When the message is sent
  — idle, steering, or as a skill's argument — the files it names follow the text in one
  system reminder, so the model has their contents without a read. A binary file is named
  only; a long one is cut at the `read` tool's 50 KB.
- **The resume command stands on its own line** after killi quits, so it copies alone.

## 0.4.4 — 2026-10-24

- **A first run can start from omp too.** Without a config, the import offers now include
  omp beside Kimi Code, pi and opencode: its `~/.omp/agent/models.yml` providers and models
  — pi's shape spelled as YAML, read by a small block-style reader of killi's own, so no YAML
  library ships — the API keys behind them (a key naming a set environment variable stays
  one; a `!command` key is skipped), its `modelRoles.default` as the default model with its
  thinking level, and its MCP servers. Only the providers that file defines come over: the
  ones omp builds in carry no endpoint or key there. Custom request headers come over from
  pi's config too now.

## 0.4.3 — 2026-10-24

- **The working row counts a retry wait down.** When a request fails and killi waits to try
  it again — up to about 40 s of backoff, or longer when the provider says so — the row said
  `working 45s` while nothing was happening, and the `⚠ retry 2 in 8s` line above it stood
  still. It now reads `retrying in 8s · attempt 2` with the seconds ticking, and returns to
  the turn's elapsed time once the next request is in flight.

## 0.4.2 — 2026-10-24

- **A command can no longer take the terminal from killi.** Every process killi starts — bash
  commands, hooks, MCP servers, the headless browser — now runs in a session of its own, not
  only a process group. An interactive shell such as `zsh -i` opens `/dev/tty` and could make
  itself the terminal's foreground group; killi's next keystroke then stopped it with SIGTTIN,
  and the user's shell left the prompt in raw mode with the mouse still reporting, so scrolling
  typed `65;48;33M` into it. A new session has no controlling terminal, so a child cannot grab
  it, and killi stays in the foreground. Each child is still ended with everything it started.
- **A suspended killi gives the terminal back.** Should killi be stopped anyway — now only by an
  explicit `kill -TSTP`, since Ctrl+Z is a key in raw mode — it restores the terminal first
  (cooked mode, mouse reports and bracketed paste off, the live area erased), then takes it
  again and repaints when continued, so a stopped session never leaves the shell in raw mode.

- **`/update-config`, a built-in skill about killi's own configuration.** It lists every
  file under `~/.killi` and in the project, every key of `config.toml`, `mcp.json` and the
  hooks with its default, and what applies on `/reload` against the next start, so the agent
  can show the setup or change it. It describes the version running: a test fails when a
  config key is added without being described. A skill folder of the same name still wins.

## 0.4.0 — 2026-10-24

- **Streams cannot end in the middle and pass as replies.** Malformed SSE data, an
  unconsumed stream tail or a missing protocol terminator now retries instead of recording a
  partial answer or acting on cut-off tool arguments. Replies stopped at the output limit are
  returned for continuation, while filters and refusals are no longer repeated unchanged.
- **Structured reasoning survives a tool call.** OpenAI-compatible `reasoning_details` are
  kept by item and replayed to the endpoint that produced them, including Kimi's stream-only
  indexes being left out on replay; Anthropic-compatible sessions still receive the matching
  scalar reasoning when they cannot use those structured items.
- **Output fits the context that is left.** Each wire format caps its output by the estimated
  remaining window (with images reserved as images, not as base64 text), older Claude thinking
  budgets stay below `max_tokens`, and compaction counts the messages added since the last
  billed request. A conversation that already overflowed is summarized from a reduced copy
  without editing signed reasoning.
- **Reads run together.** Consecutive `read`, `grep` and `glob` calls in one reply run in
  parallel and answer in call order; hooks and every other tool keep the old serial order.
  A repeated call whose result keeps changing warns instead of ending the turn, and a turn's
  subagents share one swarm budget.
- **Search says when it could not search.** Ordinary grep reads line by line, traversal and
  read failures are reported instead of becoming "no matches", and a failed command keeps the
  start of its output with the tail, in the same 50KB budget, so the first error is not buried.
- **Eval reports count every repeat.** `eval.py` keeps all runs of each tool's latest version
  and model, excludes records with failed metrics from performance means instead of counting
  them as zeroes, and shows `N/A` when there is nothing valid to average.

## 0.3.1 — 2026-10-24

- **A queued message leaves the queue once it is sent.** A message typed while the agent
  works went into the conversation at its next step, often within seconds now that a message
  ends a wait, but it kept saying "Ctrl+S sends it now" until the turn ended, and Ctrl+S then
  did nothing because nothing was waiting. Once the agent takes it, it now prints as your
  message, and the queue holds only what Ctrl+S can still send.
- **Ctrl+C clears a draft first.** While the agent works, or asks you something, Ctrl+C
  interrupted it even with a half-typed message in the prompt. It now clears the prompt, as
  when idle; on an empty prompt it interrupts.

## 0.3.0 — 2026-10-23

- **Finished calls are quiet.** Every tool row began with a lagoon tick, which marked nothing.
  A finished call's `✓` is now faint, so what is running or has failed is what the eye finds;
  the `$` of a bash row is faint too, and a path keeps its folders muted so the file stands
  out. Lagoon is left for work in progress, modes, commands and the selected row, and the
  prompt's caret is coral, like the messages it becomes.
- **Diffs on stripes, code on chips.** In 24-bit color an added or removed line sits on a
  soft green or red stripe to the window's edge, its sign colored and its text left alone;
  inline code sits on a chip instead of being teal. 256 colors keep the colored text. A code
  block no longer ends in an empty gutter row.
- **Colors follow your terminal.** killi asks the terminal for its background and foreground
  and derives its grays, tints and stripes from them, so they belong to any theme: before, the
  band behind your messages was a blue-green slab on Kil's Ember and Dusk, and on a light theme
  Kil's dim made secondary text darker than body text. With no answer, or `[ui] theme` set, the
  fixed shades stay.
- **One palette.** The banner's gradient now starts at lagoon, and the status line's three
  hues (effort, tokens, branch) share one lightness and chroma instead of being the most
  saturated thing on screen. The status line keeps the model and mode at the left and the
  figures at the right edge, with the model muted.
- **A cut always says so.** Menu descriptions, the banner's lines and the hints under a list
  were cut at the window's edge without a mark (`effort hig`, `Esc cl`); they end in `…` now.
  Hints drop their least useful items before cutting one, the banner's hints wrap between
  items, and a blank row sets a list's hints off from the status line.
- **A compact banner.** In a window narrower than 70 columns or shorter than 30 rows the
  banner is the gradient `killi` and the setup lines: 4 rows instead of 10 at 80x24.
- **Fewer rows that repeat.** A task-list update prints no row unless it failed, since the
  list is on screen; `Ctrl+O` is named once per session, by the first row that leaves output
  out; the turn's trailer reads `18.8k in · 78% cached · 922 out`, like the status line.
- **`scripts/frames.py`** draws killi's screens at any size and on any of Kil's themes from a
  scripted provider, with no model and none of your config.

## 0.2.41 — 2026-10-23

- **The prompt wraps at spaces.** A long message broke in the middle of a word; now rows
  break between words, and only a word longer than a row is split.
- **`/help` wraps under its column.** A long description went back to the left edge; it now
  hangs under the description column.
- **Singular counts.** "1 prompt", "1 request", "1 tool call", "1 line", "1 file" instead of
  "1 prompts" and "file(s)".
- **A long folder in the banner is cut at a folder boundary** (`…/code/killi`), not
  mid-name.

## 0.2.40 — 2026-10-23

- **A message ends a wait.** A message typed while `bash` or `task_output` with `wait` was
  waiting only reached the model when the call ended, up to five minutes later, which read as
  a hang (a CI wait held back three "is it stuck?" messages in one session). Now the wait
  stops when the message is queued: `bash` moves its command to a background task, as it
  does at its timeout, and `task_output` returns what it has; the model reads the message on
  its next request and can wait again. Subagents are not cut short.
- **`/effort` works while the agent works.** `/effort low` typed mid-turn is checked against
  the model's efforts at once and applied when the turn ends, before the next prompt; the
  slash menu offers it, and its choices, meanwhile.

## 0.2.39 — 2026-10-23

- **A message typed mid-turn comes before the next command, not after the batch.** It
  already waited only for the tool call running, in the docs; in the code it waited for every
  call in the reply. Now the calls after the running one are answered as not run, so the
  message reaches the model as soon as that call ends and the model runs them again if they're
  still needed. Ctrl+S still cuts the running call itself.

## 0.2.38 — 2026-10-23

- **A first run that starts from the agent you already use.** Without a config, `killi`
  offers to import from the coding agents it finds on the machine — Kimi Code, pi and
  opencode — carrying over their providers, models, API keys, default model, thinking level
  and MCP servers into killi's layout; providers those tools only reach through an account
  login are skipped. omp's config is YAML, which killi doesn't read, so it isn't offered yet.
- **A first run that ends on a session.** When the model killi would start on has no
  key — `$OPENAI_API_KEY` isn't set, say — it offers to paste the key, stores it under
  `[providers.*]` in `~/.killi/config.toml` with echo off, or to start on another configured
  model, rewriting `default_model`. Declining, a `-p` run or a piped start still ends on one
  line naming the variable to export or the line to set, and the first-launch command
  question is only asked once a model can start.

## 0.2.37 — 2026-10-23

- **A recap after each turn, and `/recap`.** A turn that completed and used tools is followed
  by a recap of the session in 100 characters or fewer, in your language, printed under the
  turn's totals; `/recap` asks for one at any time and `[ui] recap = false` turns the automatic
  one off. It is asked like `/btw`: neither the request nor the reply enters the conversation or
  the log, the cached prefix still hits, sending anything else cancels it, and the limit is cut
  in code when the model writes more. Details in `docs/decisions.md`, item 36.
- **Waiting on a task is no longer a repeat.** The repeat breaker counted a `task_output` wait
  as the same call each time, so the third wait on a long CI job was told "try a different
  approach" and the eighth ended the turn. A wait now repeats only when its result does.
- **`ask_user_question` takes labelled options.** An option given as `{label, description}`
  shows as "label — description" instead of being refused.
- **`scripts/sessions.py` paired reasoning with the wrong request.** A request's `usage` is
  logged just before its assistant message; the script matched each message to the next
  request's usage, so it reported about a third of the reasoning as lost (Muse: 417 of 634
  kept; really 632 of 660). It also no longer lists `task_output` waits as repeated calls.

## 0.2.36 — 2026-10-23

- **First-launch command guide.** The first interactive start asks for another command to
  start killi with (such as `dw`), creates it as a symlink beside the binary, and remembers
  the choice; pressing Enter keeps `killi`. Existing commands are never overwritten.
- **Queued messages name their shortcut.** A message queued while the agent works now
  reads "(sent at the next step · Ctrl+S sends it now)", so the way to send it at once is
  there on the row instead of only in the help.

## 0.2.35 — 2026-10-23

- **Memory and waits, from an audit.** The session log is written a line at a time, not a
  fragment at a time (200 tool results: 3.7 s to 41 ms). `read` refuses a text file over
  10 MB and `fetch_url` stops at 10 MB and checks the type before downloading, where each took
  hundreds of MB. `bash` keeps the tail of a huge output in 22 MB, not 166 MB, and finished
  background tasks give their output back. `cmd &` without a redirect returns at once instead
  of at the timeout. A hook's timeout covers its input and ends what it started, an
  interrupted page render removes its browser profile, and `edit` with `replace_all` over
  100,000 matches takes 68 ms, not 32 s. A conversation too long to summarize is cut down and
  summarized instead of failing every turn; the repeat breaker starts over with each prompt.
  Details in `docs/decisions.md`, item 35.

## 0.2.34 — 2026-10-23

- **The size and memory chart compares opencode 2.** killi is 6.4 MB and runs a prompt in
  15.3 MB; opencode 2.1.3 is 204.4 MB and 332 MB, and sends 15,014 tokens before you type to
  killi's 3,564. killi's own row is re-measured on 0.2.33. `scripts/bench.py` takes
  `--tools killi,opencode` to measure some tools and keep the others' rows. The binary itself
  is unchanged apart from its version.

## 0.2.33 — 2026-10-23

- **Bash rows start with `$`, not the word `bash`.** Most tool rows are shell commands, so the
  same word opened nearly every line. They now read `✓ $ cargo test · 12 passed`, with a dim
  `$`; the other tools keep their bold name, so they stand out among the shell rows.

## 0.2.32 — 2026-10-23

- **Ctrl+S sends your message now.** While the agent works, Enter queues a message for its
  next step; Ctrl+S ends the step like Esc, answers the tool calls it cut, and starts the next
  turn at once with the queued messages and whatever is typed, as one prompt. With nothing
  queued or typed it does nothing.

## 0.2.31 — 2026-10-23

- **`killi update` shows what it is doing.** On a terminal it draws a live row while it checks
  for a release and downloads it: the working row's braille wave and wordmark, then the version
  being fetched with a gradient bar, the size so far and the speed, dropping the speed and then
  the sizes on a narrow terminal. It ends with a check mark, and Ctrl-C clears the row and
  restores the cursor. Piped output and `NO_COLOR` get the same plain lines as before.

## 0.2.30 — 2026-10-23

- **A new working animation.** The `killi` wordmark alone was too quiet to notice. The working
  row now starts with a braille ribbon that rises from a flat line into a wave rolling to the
  right a dot column per tick, then the wordmark fading in, the logo's gradient flowing through
  both. It replaces the glint that crossed the wordmark.

## 0.2.29 — 2026-10-23

- **The working row has room, and a livelier wordmark.** A blank row now separates the
  `killi working` row from the tool output or prose above it (running tool calls still follow
  their finished ones directly). The wordmark shows the logo's whole sky-to-violet gradient,
  not a slice of it, flowing through the letters; a soft glint with a long tail crosses every
  few seconds and the word rests in between, with no bold flicker.

## 0.2.28 — 2026-10-23

- **The working row has some presence.** Elapsed time is bold, `Esc` follows the key-hint
  convention in lagoon, and the separator is faint — the whole row in dim looked stingy.
- **The live area no longer touches the scrollback.** Streaming preview text is separated
  from the conversation by a blank row, the way the other live-area sections already are.

## 0.2.27 — 2026-10-23

- **A skill sees the image pasted beside it.** `/lean-build make it nicer [Image #1]` dropped
  the image: the command carried only its text, so the model got the literal `[Image #1]` and
  said it couldn't see it. A skill or `/swarm` now sends the image the way a plain prompt does.

## 0.2.26 — 2026-10-23

- **Waiting on a job ends when the job ends.** `task_output` with `wait` now waits for what a
  command left running too, not only its shell: after `nohup job &` it used to return at once,
  so the agent fell back on `sleep 270; tail log` and slept the full time, even on a job that
  had failed in a second (one session lost 3,045 s that way). A foreground command that opens
  with `sleep` of 30 s or more is not run; the error points to `task_output` with `wait`, or an
  `until <check>; do sleep 5; done` loop. `run_in_background` is not affected.
- **`/btw` says what the agent is waiting on.** While a `bash` or `task_output` call is in
  flight, the side question is told how long it has run, how long since its last output and its
  last five lines, so "is it stuck?" gets an answer from facts. Before, it only knew "Still
  running".
- `scripts/sessions.py` flags sessions that spent 120 s or more in commands that open with a
  fixed `sleep`.

## 0.2.25 — 2026-10-23

- **Fullscreen mode** (`[ui] fullscreen = true`; on by default in Kil, off elsewhere). killi
  takes the alternate screen: the prompt and status line stay on the bottom rows and only
  the conversation scrolls above them, with the wheel, PageUp and PageDown (typing returns to
  the newest row). The conversation is laid out again whenever the pane or tab changes
  width, so tool lines, prose, your messages, tables and the banner follow it; before, only
  the prompt did and the rest kept the old width. Quitting prints the whole conversation to
  the terminal again; a signal or a panic restores the terminal but can't print it (the
  session log has it). Outside Kil, mouse reports mean selecting text takes Shift (Option in
  some terminals).
- **The prompt and status bar stay on the bottom row** also in the default mode while the
  conversation is shorter than the screen, with the banner above and blank space between;
  opening the slash menu or a question fills that space instead of moving the screen. Once
  the conversation is longer, nothing changes. killi asks the terminal where the cursor is
  at start (`CSI 6n`), so a terminal that doesn't answer it waits 2 s and keeps the old
  layout.
- **A finished turn no longer leaves a stale task list.** When the agent ends its reply with
  `todo_write` items still open, killi asks it once to mark what is done (or carry on), as it
  already does for background tasks left running; `-p` runs and subagents are left alone.
- **`ask_user_question` with the wrong arguments** (no `question`, or options that are objects
  instead of strings) is sent back to the model as an error. Before, the user was shown a
  blank question with no choices.

## 0.2.24 — 2026-10-22

- **Sessions clean up after themselves.** A command that leaves something running, such as
  `nohup server &`, becomes a background task instead of being forgotten. When a turn ends
  with tasks still running, killi asks the agent once to stop what nothing needs or say why
  it stays. Ending the session or a `-p` run stops the rest and names them (`--json`:
  `stopped`), now also when the terminal window is closed, on SIGTERM, and on Ctrl+C under
  `-p`.
- **The slash menu while the agent works** offers what runs then: `/btw`, `/plan`,
  `/swarm`, `/later` and `/help`. Before, `/` showed nothing until the turn ended.

## 0.2.23 — 2026-10-22

- **Images in the prompt.** Ctrl+V pastes the clipboard's image (a screenshot, or an image
  file copied in Finder) as `[Image #1]`; Cmd+V does too in Kil 0.0.13, which tells killi
  when the clipboard holds only an image. Large images are shrunk as `read` shrinks them,
  deleting the placeholder drops the image, and a model without `image_in` says so. Images
  pasted while the agent works go with your message at its next step.
- **The banner keeps up.** After `/model`, `/effort` or `/reload` it is drawn again with
  what is now in use, while it is still on screen; before, it kept the model the session
  started with.
- **The banner lists the setup in its column**, one row each: `rules` (the AGENTS.md files
  and their tokens), `skills`, `mcp`, a custom `prompt` and what is noted for `later`, with
  the model in bold and effort and tokens in the status line's colors. It used to be one dim
  line that ran off narrow screens. The keys under it are in lagoon, and an MCP server that
  didn't start is a warning of its own.

## 0.2.22 — 2026-10-22

- **A reply that leaves something for later without noting it gets a nudge.** When the
  agent's final message says it left work out, deferred it or made it a follow-up, and it
  didn't call `later` in that turn, a dim line under the reply says so.
- **`/session` names the later list** when it has open items, so another agent reading the
  handoff sees what was put off too.

## 0.2.21 — 2026-10-22

- **`later`: what the agent won't do now is written down the moment it sees it.** A new
  tool notes a blocker, a bug in passing or an improvement, with where, into one list per
  folder (`~/.killi/sessions/<folder>/later.md`, open items only), and the prompt tells the
  agent to use it right then rather than in the final message. `/later` shows the list
  numbered, `/later done 3` (or the tool's `done`) crosses one off, and the banner says how
  many are open.
- **Diffs show whole.** An edit's diff is shown up to 40 rows (was 16), so a typical change
  no longer ends in `… 5 more lines`; a longer one says `· Ctrl+O`, and Ctrl+O now shows the
  diff itself rather than the tool's text.
- **Kil shows killi's notifications itself** from Kil 0.0.11, which takes OSC 9 and goes to
  the pane when the notification is clicked. On an older Kil the notification is still
  posted in Kil's name, so clicking it brings Kil forward.

## 0.2.20 — 2026-10-22

- **`/session` hands a session to another agent.** It copies the session's id, the path of
  its log, the model, effort, prompts, requests, tool calls and tokens, the prompts so far,
  and a line on how the log is laid out. Paste that into another agent and it can read every
  message, tool call, result and usage record of this session from the log, to debug or
  tune killi. The copy goes through the terminal (OSC 52) and `pbcopy`.
- **`/prune` clears old sessions.** It offers how many of the newest sessions to keep (5 to
  200, each saying how many it removes), or `/prune 20` keeps that many at once. Every other
  session on the machine goes, with its saved outputs and subagent logs; the running session
  always stays, and the notice says how many went and how much space they took.

## 0.2.19 — 2026-10-22

- **A light terminal gets the light palette on its own.** At start killi asks the terminal
  for its background color (OSC 11) and picks the theme by its brightness, so iTerm2,
  Ghostty, WezTerm, kitty and Terminal.app on a light background no longer need
  `COLORFGBG` or `[ui] theme`. A terminal that doesn't answer within 200 ms keeps the old
  detection; `[ui] theme` skips the question.
- **Clicking a notification comes back to the terminal.** On a terminal without its own
  notifications (Kil, Terminal.app, VS Code), the "Done" notification is posted in the name
  of the app the terminal runs in, so clicking it brings that app to the front instead of
  opening Script Editor. iTerm2, Ghostty, WezTerm and kitty keep their own (OSC 9).
- **The README's screenshots show the current design**, drawn from a real run by
  `scripts/screenshot.py`: it runs killi in a pseudo-terminal and draws the screen as an
  SVG, cell for cell, so a screenshot is one command instead of a cropped window grab.

## 0.2.18 — 2026-10-22

- **The design system's own colors.** On a terminal that announces 24-bit color
  (`COLORTERM=truecolor`, as iTerm2, Ghostty, WezTerm and kitty do), lagoon, fin, warn,
  danger, the faint marks, the status line's effort, tokens and branch, and the tint behind your messages and the selected row are now the
  exact tokens of `docs/killi-design-system.html`, so the band behind your message is the
  teal slab the design shows instead of a grey one. Other terminals keep the nearest
  256-color shades.
- **The empty prompt says what it takes.** A faint `ask, or / for commands and skills` sits
  after the caret until you type, and while the agent works it reads `a message for the next
  step · /btw asks on the side`, so the keys the banner showed stay discoverable after it has
  scrolled away.

## 0.2.17 — 2026-10-22

- **The status line no longer flashes while the agent works.** The live area is painted in one
  write inside a synchronized update, with the cursor hidden, and a spinner tick rewrites only
  the rows that changed. In a 4 s turn the status line was rewritten 59 times, now about 10, and
  only when its content changed.
- **The status line colors each kind of figure.** The effort, the token counts with the cache
  rate and the git branch each have their own hue (`effort`, `tokens`, `branch` in the design
  system), `│` is faint, and the context figures and a dirty `*` turn yellow, the meter from
  80%. The banner shows the effort in its color too.
- **Room to read.** One rule decides where blank rows go: notices, errors, questions,
  `/help`, `Ctrl+O` output and `/btw` answers are each set apart, and a thought no longer
  touches the prose after it. A blank row sits above the prompt and above the task list, and
  under the prompt before a picker or a question's choices, so the conversation, the work and
  the prompt don't touch. `/help` lines up its columns. A failed request shows `HTTP 401:
  Invalid API key` instead of the raw JSON, and no `0 in, 0% cached` summary after it.
- **`/btw` is a block you can see.** While it is answered it shows as `◐ btw <question> · 2s`
  in the live area. The answer is one block: the question, the answer hung off the `│` gutter
  and a last line saying it is not kept. If the model is in the middle of a paragraph the
  block waits for its end instead of cutting it in two.

## 0.2.16 — 2026-10-22

- **A resumed session shows its conversation again.** `killi -r`, `-c` and `/resume` print the
  last 8 prompts with the model's replies and each tool call with its result, a long prompt
  folded after 6 lines. The context meter starts at the size the session had.
- **A spent usage limit fails at once.** A 429 that says the quota or usage limit is used up
  (or a `Retry-After` over a minute) is no longer retried ten times; the error shows the
  provider's reset time and points to `/model`.
- **The repeat breaker stops sooner and says why.** It stops at 8 identical tool calls (was
  12), warns that the result was the same, and the notice says what to do next. A command
  that printed nothing now reports `(no output, exit code 0)`.
- **`bash` takes a `cwd`.** Run a command in another folder, such as a worktree, without
  `cd … &&` on every call.
- **Logs keep time.** Every log record has a `ts` (milliseconds); a request's usage record
  has its `ms`, and a tool result keeps how it ended and how long it took. The log notes once
  when a provider bills reasoning tokens but sends no reasoning. Sessions that never got a
  prompt no longer leave a log behind.

## 0.2.15 — 2026-10-22

- **A polished conversation, following the new design system** (`docs/killi-design-system.html`).
  Two colors with one meaning each: lagoon for killi (the prompt caret, running and finished
  work, plan and swarm mode, commands, inline code, links) and orange for you (your messages,
  questions, your answers). Finished tool calls are `✓` or `✗` with the tool's name in bold,
  a running call turns `◐` in the same column, and output and diffs hang off a faint `│`
  gutter. The task list marks tasks `✓ ◐ ○`; the context meter is lagoon and turns yellow
  from 80%. The `killi` spinner now shows once, on a working row that stays while the agent
  works. Every state keeps a glyph, so it still reads with `NO_COLOR`.

## 0.2.14 — 2026-10-22

- **`/reload` takes effect without a restart.** Skills added or edited since the session
  started can now be loaded by the model and run as `/<skill>`, and they show in the slash
  menu. AGENTS.md changes and `[prompt]` reach `/new` sessions too. A broken `config.toml`
  now shows an error instead of being ignored. A session that started with no skills still
  needs a restart before the model can load one; `/<skill>` runs it meanwhile.

## 0.2.13 — 2026-10-22

- **Sessions share MCP servers.** Stdio servers now run in one shared `killi mcp-serve`
  process, so every killi on the machine uses the same server instead of starting its own. It
  starts on first use, as servers always have, and exits 15 minutes after the last session
  lets go. A server that exits is started again on the next call. User servers from
  `~/.killi/mcp.json` start in the home folder, project servers in the project root.
- **`/mcp`** lists the MCP servers and turns one on or off with Enter, for this session and
  new ones; `/mcp <server>` toggles one directly. The model is told, and calls to a server
  that is off are refused.
- **Choosing a skill in the slash menu no longer runs it.** Tab or Enter puts `/<skill> ` in
  the prompt so you can add a request, then Enter sends it. Built-in commands still run at once.

## 0.2.12 — 2026-10-22

- **`/btw <question>`** asks a side question about the conversation, also while the agent
  works: type it and press Enter mid-turn. The answer shows in the transcript, and neither the
  question nor the answer is added to the conversation.
- **New sessions start on your last pick.** The model and effort last chosen with `/model` or
  `/effort` are remembered in `~/.killi/last-model.json`, and a new session starts on them
  unless `-m` names a model. `/new` keeps the model and effort in use, and a resumed session
  continues on the model and effort it last ran on, as the log now records each switch.
- **The status line shows the model the agent runs on**, also after `/new` and `/resume`,
  which used to go back to the startup model while it showed the switched one. `/model` now
  says that the conversation carries over.
- **Tab selects like Enter** in the slash menu, the model, effort and session lists, and the
  agent's questions.

## 0.2.11 — 2026-10-22

- **The logo as the spinner.** While the agent thinks, runs a tool or works, a `killi`
  wordmark replaces the braille dots: the letters fade in one by one, then the banner's
  gradient drifts through them as a bright spot sweeps across.

## 0.2.10 — 2026-10-22

- **Responsive status line.** In a narrow terminal the status line drops cache and token
  detail, then the context bar and the branch, instead of cutting off at the edge; the model
  and mode always stay.
- **Timers move up a unit.** Elapsed times read `59s`, then `1m05s`, then `1h02m`, instead of
  a growing count of seconds.

## 0.2.9 — 2026-10-22

- **`web_search`.** Searches Brave, through its API or Tavily's with a key under `[search]`,
  or, with none, Brave's public results page.
- **`fetch_url` renders pages.** `render` runs a page's JavaScript in headless Chrome (also
  tried automatically when the static HTML has no readable text), `screenshot` returns a
  picture of the page for checking a local dev server's UI, `raw` returns the body as is, and
  GitHub `blob` URLs fetch the raw file.
- **Better `grep`.** `context` lines around matches, `output` modes `files` and `count`, and
  `multiline` patterns, so fewer follow-up `read` calls.

## 0.2.8 — 2026-10-22

- **Your message shows at once.** Pressing Enter puts the message in the transcript before the
  undo snapshot is taken, so it no longer vanishes for a moment in large repositories.
- **Slash menu anywhere.** A `/` that starts a word, not only the first one, offers commands
  and skills, and known `/commands` in the prompt are drawn in the accent color.

## 0.2.7 — 2026-10-22

- **Richer Markdown.** Tables line up and shrink to the window, links show their address,
  code blocks get a gutter and a language label with colors for Rust, JS/TS, Python, shell,
  Go, JSON, TOML/YAML and diffs, and there is *italic*, ~~strikethrough~~, nested bullets,
  task lists and numbered-list styling.
- **Themes and `NO_COLOR`.** `[ui] theme = "dark" | "light"` picks the palette; without it
  killi reads `COLORFGBG`. `NO_COLOR` turns colors off and keeps bold and dim.
- **Easier to scan.** Your messages sit on a tinted band, the selected row of a menu is
  highlighted, pickers have a titled rule, bash calls show the first lines of their output
  (the last lines when they fail) and how long they took, `Ctrl+O` steps back through the last
  ten outputs, the task list shows a count, the status line groups its parts, quick turns
  skip the cost line, and common errors (key, rate limit, model, network, full context) add a
  hint.

## 0.2.6 — 2026-10-22

- **Quitting says how to come back.** When an interactive session with prompts ends, killi
  prints `killi -r <log>` to continue it.
- **`/clear` clears the screen.** `/clear` (and `/new`) now clear the screen and scrollback and
  show the banner again; the last session stays saved and `/resume` reopens it.

## 0.2.5 — 2026-10-22

- **Pickers filter as you type.** In `/model`, `/effort` and `/resume`, typing narrows the
  list with the slash menu's fuzzy matcher (`q38` finds `qwen/qwen3.8-max`), best match
  first; Backspace widens it again.

## 0.2.4 — 2026-10-22

- **First run sets you up.** Started in a terminal without a config, `killi` offers to import
  Kimi Code's providers, models and MCP servers and then starts; without Kimi Code it offers
  to write the starting config to edit. `killi -p` and piped runs still just say what to run.

## 0.2.3 — 2026-10-22

- **Swarms.** The `agent_swarm` tool runs one subagent per item of a prompt template (up to
  128, 8 at a time; `[agent] swarm_parallel` changes that) and returns every report in item
  order. `/swarm` turns swarm mode on or off, telling the agent to split its work this way;
  `/swarm <task>` runs one task in it.
- **The system prompt in your config.** Its guidance is under `[prompt] system` in
  `~/.killi/config.toml`, to read and edit; `/reload` applies changes. `killi init` adds it to an
  existing config.
- **Safety rules in the prompt:** git commits, pushes and resets only when asked, no secrets
  read or sent, no quiet workarounds or shrinking the task when something is blocked, and a
  check of every explicit requirement before the final reply.
- In `killi -p`, a subagent's first line no longer runs onto the line of the call that
  started it.
- **First run.** Without a config, killi says to run `killi init` or `killi import-kimi`
  instead of showing an OS error, and the installer suggests `killi init` too.

## 0.2.2 — 2026-10-22

- **Slash menu.** Typing `/` opens a menu of commands and skills that narrows as you type,
  ranked with the fuzzy matcher Kimi Code uses, so `/rev` finds `code-review`; skills whose
  description mentions the word follow. ↑↓ choose, Tab completes, Enter runs, Esc closes.
  After `/model ` or `/effort ` it offers the models or efforts, starting on the current one.
- **`/effort`** (or `/thinking`) switches the thinking effort for the session, from a list or
  as `/effort high`; the status line shows it. `/new` is the main name for `/clear`, and
  `/quit` and `/q` exit too. `/skill:<name>` runs a skill, as in Kimi Code.
- **A banner** at start: killi in gradient block letters, with the version, model, effort and
  folder beside it.
- **Tidier output.**
  - The model's text wraps between words, with list items indented under their text.
  - Code blocks show without their fences.
  - Edits show a line diff with line numbers and a little context, instead of the whole old
    and new text.
  - Tool lines stay on one line, with paths relative to the folder and a leading
    `cd <folder> &&` left out.
  - Retry notices show the provider's message instead of the raw JSON.
- **Lists and the prompt.**
  - The model and effort lists and the agent's questions open under the prompt, in the
    same style as the slash menu.
  - The prompt sits between two rules, which turn yellow in plan mode.
  - The status line has a context gauge.

## 0.2.1 — 2026-10-22

- `killi init` writes a starting `~/.killi/config.toml` for machines without Kimi Code.
- The system prompt lists the top of the working directory, so the agent starts without an
  `ls` round trip, as Kimi Code does.
- A message typed during the agent's final reply is answered in the same turn instead of
  waiting for your next prompt.
- `/undo` and other commands typed while the agent works stay in the prompt instead of being
  sent to the model.
- Cleaner transcript: no doubled blank lines, and short error summaries end on a whole word.
  The live area never grows taller than the window, and resizing no longer shifts it.
- Resumed and compacted sessions list your earlier prompts again, in the banner, the history
  and `/resume`.

## 0.2.0 — 2026-10-22

- **Interactive mode.** Run `killi` with no arguments: the conversation prints into your
  terminal's scrollback, with a live area at the bottom for what's happening, the task list,
  the prompt and a status line (model, plan mode, context used, git branch, tokens).
  - Type while the agent works and your message reaches it at its next step; Esc interrupts.
  - Thinking shows as one dim line; Ctrl+O prints the last thought or tool output in full.
  - Edits show a small diff; every tool line says what it found ("412 lines", "7 matches").
  - A desktop notification when a turn takes longer than 10 seconds.
- **Plan mode** (Shift+Tab or `/plan`): the agent researches and plans, writes are blocked and
  bash runs only read-only commands, until you approve its plan.
- **Anthropic and OpenAI Responses providers** besides OpenAI chat: MiniMax, Claude and any
  `type = "anthropic"` or `protocol = "openai_responses"` model work, with prompt caching.
- **Subagents**: the `agent` tool runs up to 4 in parallel on the same model and cached prompt;
  `fork: true` gives one the whole conversation.
- **Background tasks**: `bash` with `run_in_background`, or any command that outlives its
  timeout, keeps running; `task_output` and `task_stop` manage it.
- **Sessions**: `killi -c` continues the last session here, `killi -r` or `/resume` picks one;
  long conversations compact themselves (or `/compact`), keeping your requests word for word.
- **Undo**: `/undo` puts files back as they were before the last turn, including changes made
  by commands, using a separate git store under `~/.killi/snapshots/`.
- **Skills** from `~/.agents/skills` and the project: names in the prompt, loaded on demand, or
  run as `/skill-name`. **MCP servers** through one `mcp` tool, started on first use.
  **Hooks** with Claude Code's protocol, configured in `[[hooks.<Event>]]`.
- `fetch_url` reads web pages as Markdown; `read` shows images to models that can see them;
  `todo_write` and `ask_user_question` tools.
- Nested `AGENTS.md` files are pointed out when the agent works in their folders.

## 0.1.1 — 2026-10-22

- **Tidier output.** Tool calls are one line each, the model's text sits between them with a
  blank line on either side, and the header and summary are dimmed when printing to a
  terminal. `NO_COLOR` turns colors off.
- Commands shown in tool lines print the working directory as `.`.
- The model is told each command starts in the working directory, so it stops prefixing
  `cd /full/path &&`.

## 0.1.0 — 2026-10-22

- First release: `killi -p` runs one task with any OpenAI-compatible model, using `read`,
  `write`, `edit`, `bash`, `grep` and `glob`.
- `killi import-kimi` copies providers and models from Kimi Code's config.
- `killi update` and `install.sh` install the latest release after checking its checksum.
- `--json` prints one summary with tokens, cache hits and time.
