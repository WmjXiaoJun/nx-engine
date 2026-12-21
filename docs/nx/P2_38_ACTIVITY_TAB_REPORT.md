# P2-38 Report — 活动 / Activity tab: session prompt/assistant/system feed

> **Follow-up:** P2-39 adds the 内容库 / Content tab (scenes/projects/assets
> read-only library); all 36 E2Es pass. See `P2_39_CONTENT_LIBRARY_REPORT.md`
> and RFC 0051.

- Date: 2026-12-21
- Baseline: P2-37 code `b657761` / docs `3e5d421` (Rust 573 / 5 ignored; server
  147; MCP 10; 34 Studio E2Es 502 checks; mock 332; CI run `50773014963` 5/5)
- Following the user's “其它的按计划继续开发”: adds the reference screenshot's
  **活动 / Activity** tab — a session-scoped feed of user prompts, assistant
  replies and system events, with stats, kind filters, clear-feed and links to
  Jobs / 输出日志. Honest: in-memory only, client-derived, duplicates conversation
  content. Studio-only; no server change.
- Goal round 17 (goal extended to 20 rounds on the user's request).

## 1. Result

![活动 / Activity tab: 活动 4 · 提示 1 · 助手 1 · 系统 2 · 错误 0 · revision 1; prompt/assistant/system rows newest first; filters 全部/提示/助手/系统/错误](screenshots/studio-activity-tab.png)

- New drawer tab **活动 / Activity** + statusbar `活动`; panel `zone-activity`
  (`#activity-body`, `#activity-meta`), index 09, Profiler renumbered 10, placed
  after History / before Profiler. Existing 提示 / 控制台 unchanged.
- `state.activity` (cap 200, in-memory), `recordActivity(kind, level, text,
  {code})`; hooks: `appendUserMessage` → `prompt`; `presentAssistant` →
  `assistant` (assistant_message or `计划 N 步：…`); `appendSystem` → `system`
  with level/code (apply/review/undo/checkpoint/restore/error feedback).
- `renderActivity()`: stats `[data-activity-stat]` total/prompts/assistants/
  systems/errors/revision; `#activity-meta`; honest note; filters
  `[data-activity-filter]` 全部/提示/助手/系统/错误; `#activity-clear-btn`
  (feed only); `#activity-open-jobs` / `#activity-open-logs`; newest-first
  latest 100 rows `.activity-row[data-activity-id][data-kind][data-level]`
  with time/kind/text/code; `#activity-empty`; CSS `.activity-*`.
- E2E `browser-activity-tab-e2e.mjs` (4158 / CDP 9372): **15/15** — fresh
  zeros/disabled clear/five filters/empty; honest note; prompt→assistant→
  accept feed rows + stats; filters; undo adds 已撤销 system row; refresh
  clears feed (Jobs persists); X drag after reload records again; clear leaves
  transcript/Jobs intact; Jobs link; no JS/console errors.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Activity tab E2E | **15/15** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / autosave / draft recovery | 11 / 10 / 12 |
| Output-log export / profiler / shot auto-sync | 10 / 11 / 13 |
| Jobs history / AABB pivot / history | 12 / 13 / 10 |
| Viewport layout / shell / assets / legacy / picker | 16 / 25 / 18 / 58 / 11 |
| **35 Studio real-Chrome E2Es total** | **517 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50776637943` (commit `4469ed4`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/activity-tab-e2e/` (result JSON,
`activity-feed.png`, `activity-empty.png`).

## 3. Files changed

- `apps/studio/index.html`: `data-drawer-tab="activity"` tab + statusbar `活动`;
  `zone-activity` panel; Profiler index 10.
- `apps/studio/app.js`: els `activityBody`/`activityMeta`; state `activity`,
  `activityFilter`, `activitySeq`; `recordActivity` (cap 200, active re-render);
  hooks in `appendUserMessage`, `presentAssistant`, `appendSystem`;
  `renderActivity()` (stats, note, filters, clear, links, rows, empty);
  `setDrawerTab`/`renderAll` hooks.
- `apps/studio/style.css`: `.activity-*` styles.
- New E2E `crates/nx_studio_server/scripts/browser-activity-tab-e2e.mjs`.
- Docs/screenshot: RFC 0050, this report, README/USER_GUIDE/plan/demos README,
  P2_37 follow-up; `studio-activity-tab.png`.

## 4. Still NOT implemented (honest)

- Activity is in-memory **session-only**: refresh/reload/clear loses it; no
  export, no persistence, no cross-tab/session sharing; clear irreversible.
- Client-derived from transcript hooks, not a server audit feed: background /
  server-side events, network requests, exports, project open/save and silent
  state changes are not recorded; only appendUserMessage/presentAssistant/
  appendSystem messages appear; text-only rows (no payload/diff, no detail
  view, no per-row jump to revision/Jobs); duplicates content from 提示 /
  控制台; no unread badges/notifications.
- Reference UI still missing: Content / Library / Animator tabs; Profiler is
  client `api()` timings only; Jobs is a client localStorage journal; no
  per-step undo labels/jump/Diff; checkpoints session-scoped; hierarchy/
  parent-child, vertex/edge snapping, true ring occlusion, crossfade/frame-
  accurate shot playback, clip/track management, F-curves, autokey, live
  animation evaluation, live 60 fps viewport/frame streaming, project assets/
  thumbnails, keymap expansion; P2-2 legacy browser E2Es not re-run.
