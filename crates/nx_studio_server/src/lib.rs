//! `nx_studio_server` — real-engine HTTP backend for NX Studio (v2).
//!
//! The terminal frontend (`engine/apps/studio/`) talks to this crate over the
//! Studio API. v2 keeps the v0/P1 endpoints and extends them with direct
//! scene access, generation CAS, redo, checkpoints/restore, a model catalog and
//! session usage:
//!
//! * `nx_scene` + `nx_commands::SceneStore` for the scene, revision,
//!   generation, atomic transactions, validation, undo and redo;
//! * `nx_llm_api` + `nx_llm_provider_openai` (DeepSeek) for `/api/prompt`,
//!   with an offline streaming mock when no key is configured; model selection
//!   (`/api/models`, `/api/model`) is runtime-switchable between ready entries;
//! * `nx_bevy_render` (through a `--render-only` child process) for before /
//!   after frames and `nx_image_diff` for the diff image + metrics (resolution
//!   changes re-render `before` at the new size so the pair stays comparable);
//! * in-memory checkpoints (`/api/checkpoint`, `/api/restore` via
//!   `SceneStore::restore`) and usage counters (`/api/usage`).
//!
//! The HTTP layer is a small std-only HTTP/1.1 server (loopback only) so the
//! crate adds no new web framework dependency to the Bevy workspace.
//!
//! Layout:
//! * [`config`] — CLI/env parsing, paths, constants;
//! * [`error`] — Studio error shape + `CommandError` → HTTP mapping;
//! * [`body`] — request body validation for prompt/apply/checkpoint/restore/model;
//! * [`prompt`] — system prompt (revision + generation), `apply` tool JSON Schema,
//!   human op descriptions;
//! * [`mock_provider`] — offline `ProviderAdapter` streaming the warm-light batch;
//! * [`planner`] — provider selection + review-gated tool loop (revision +
//!   generation CAS, dry-run only in a store clone);
//! * [`models`] — model catalog, readiness, selection and optional `?probe=1`;
//! * [`usage`] — session usage counters (`/api/usage`);
//! * [`media`] — render helper subprocess, scene JSON, image diff, file copies;
//! * [`state`] — `StudioState`: store, audit log, metrics, usage, checkpoints,
//!   model selection and the apply/undo/redo/checkpoint/restore orchestration;
//! * [`server`] — HTTP/1.1 routing, static/media serving, handlers.

#![forbid(unsafe_code)]

pub mod body;
pub mod pick;
pub mod config;
pub mod error;
pub mod media;
pub mod mock_provider;
pub mod models;
pub mod persistence;
pub mod planner;
pub mod prompt;
pub mod server;
pub mod state;
pub mod usage;
