# RFC 0050 — 活动 / Activity tab: session-scoped prompt/assistant/system feed

- Status: implemented (P2-38, reference-aligned Activity tab; session-only, not
  a server audit/history store)
- Date: 2026-12-21
- Reference: user-provided Talos editor UI screenshot (bottom tabs Activity /
  Jobs / Content / Library / Output Log / Undo History / Profiler / Animator).
  Related: RFC 0046 (Jobs journal), RFC 0048 (History tab), P2-38 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Tab / data model

- New drawer tab `data-drawer-tab="activity"` label **活动 / Activity**, statusbar
  `活动`, panel `zone-activity` (`#activity-title`, `#activity-meta`,
  `#activity-body`), index 09; Profiler renumbered 10. Positioned after
  History and before Profiler. `setDrawerTab` accepts `activity`; `renderAll`
  re-renders it while active.
- `state.activity = []`, `state.activityFilter = 'all'`, `state.activitySeq`.
  `recordActivity(kind, level, text, {code})` pushes `{id, at, kind, level,
  text, code}`, caps at **200** entries, and re-renders the feed if the tab is
  active. Storage is **in-memory only** (refresh/clear resets; not localStorage,
  not server).
- Recording hooks (existing transcript output is unchanged):
  - `appendUserMessage(text)` → kind `prompt`, level `info` (full prompt text).
  - `presentAssistant(response, token)` → kind `assistant`, level `info`, text
    = `response.assistant_message`, or `计划 N 步：…` when only a plan exists.
  - `appendSystem(level, text, {code})` → kind `system`, level preserved
    (`info`/`success`/`warn`/`error`), code preserved. This captures apply /
    review / undo / checkpoint / restore / error feedback that already goes
    through `appendSystem`.
- No initial/intro message is recorded; a fresh session shows the empty feed.

## 2. Rendering

- Stats `[data-activity-stat]`: `total`, `prompts`, `assistants`, `systems`,
  `errors` (level === 'error'), `revision`; `#activity-meta` = `活动 N · 提示 P
  · 助手 A · 系统 S · 错误 E`.
- Honest note in `#activity-summary`: session-only feed (refresh clears);
  per-operation persistence is Jobs (localStorage); server audit log is
  输出 / 作业; clearing the feed does not affect conversation, Jobs or scene.
- Filters `[data-activity-filter]`: `all` 全部 / `prompt` 提示 / `assistant`
  助手 / `system` 系统 / `error` 错误 (`error` selects level error among
  system rows). Active filter `.is-on` + `aria-pressed`; stats stay for the
  whole session. Empty state `#activity-empty`: fresh hint or `没有匹配的活动
  （筛选：…）`.
- `#activity-clear-btn` 清空活动 (disabled when empty): sets `state.activity=[]`,
  re-renders — does **not** append a system event, does not touch transcript,
  Jobs journal or scene. `#activity-open-jobs` / `#activity-open-logs` switch
  to those tabs. Rows are newest-first (ids descending), latest 100 shown of
  200 kept.
- Row `.activity-row[data-activity-id][data-kind][data-level]`: clock time,
  kind chip 用户提示 / 助手回复 / 系统, clamped text (full text in DOM), optional
  `sys-code`. CSS `.activity-*` in `style.css`.

## 3. Verification

- New real-Chrome `browser-activity-tab-e2e.mjs` (fresh orbit, **4158 / CDP
  9372**): **15/15**:
  - fresh: six stats all 0, clear disabled, five filters, empty state; honest
    note + Jobs/Output links;
  - prompt (`warm the key light…`) → assistant/tool pending → accept: feed has
    prompt full text, assistant reply text, ≥2 system rows; newest-first ids;
    stats prompts 1 / assistants ≥1 / systems ≥2 / errors 0 / revision 1 /
    total = sum; meta matches;
  - filters prompt (1), assistant (all assistant, ≥1), system (all system,
    count = stat), error (0 rows + 错误 empty hint + stats unchanged), all
    restored;
  - undo adds a newest-first system row containing 已撤销; systems count
    increases, revision 0;
  - reload: feed empty (session-only) while Jobs journal persists;
  - after reload X drag adds a system activity again; transcript + Jobs exist;
  - 清空活动 empties feed/stats, disables clear, but transcript system messages
    and Jobs journal counts are unchanged; 作业历史 link opens Jobs;
  - no JS/console errors.
- Regressions: **35 Studio real-Chrome E2Es (517 checks)** all green — prior 34
  suites unchanged + activity 15; mock 332. Rust unchanged **573 passed / 5
  ignored** (server 147; MCP 10).
- Screenshot: `docs/nx/screenshots/studio-activity-tab.png`.

## 4. Honest gaps

- In-memory session feed only: lost on refresh/reload and when clearing; not
  shared across tabs/sessions; no export; no persistence across app restarts.
- It is a client-derived feed from transcript hooks, **not** a server audit
  log: it only records messages that already pass through appendUserMessage /
  presentAssistant / appendSystem; background/server-side events, network
  requests, exports, project open/save (non-journaled), and silent state changes
  are not recorded; clear is irreversible; no payload/diff preview; no activity
  detail drawer; no per-row links to revision/Jobs; rows are text-only.
- Duplicates content shown in 提示 / 控制台; Activity indexes it for scanning;
  no new notifications/toasts or unread badges.
- Reference UI still missing: Content / Library / Animator tabs; Profiler is
  client `api()` timings only; Jobs is a client localStorage journal; no
  per-step undo labels/jump/Diff; checkpoints session-scoped; hierarchy/
  parent-child, vertex/edge snapping, true ring occlusion, crossfade/frame-
  accurate shot playback, clip/track management, F-curves, autokey, live
  animation evaluation, live 60 fps viewport/frame streaming, project assets/
  thumbnails, keymap expansion; P2-2 legacy browser E2Es not re-run.
