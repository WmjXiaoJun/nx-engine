//! `nx_studio_server` — real-engine HTTP backend for NX Studio v0.
//!
//! The terminal frontend (`engine/apps/studio/`) was built against a mock Node
//! server whose endpoints, request bodies and state fields are the contract
//! (`apps/studio/README.md` §6). This crate keeps that contract and backs it
//! with the real engine pieces:
//!
//! * `nx_scene` + `nx_commands::SceneStore` for the scene, revision, CAS,
//!   atomic transactions, validation and undo;
//! * `nx_llm_api` + `nx_llm_provider_openai` (DeepSeek) for `/api/prompt`,
//!   with an offline streaming mock when `DEEPSEEK_API_KEY` is unset;
//! * `nx_bevy_render` (through a `--render-only` child process) for before /
//!   after frames and `nx_image_diff` for the diff image + metrics.
//!
//! The HTTP layer is a small std-only HTTP/1.1 server (loopback only) so the
//! crate adds no new web framework dependency to the Bevy workspace.
//!
//! Layout:
//! * [`config`] — CLI/env parsing, paths, constants;
//! * [`error`] — Studio error shape + `CommandError` → HTTP mapping;
//! * [`body`] — `/api/prompt` and `/api/apply` request validation;
//! * [`prompt`] — system prompt, `apply` tool JSON Schema, human op descriptions;
//! * [`mock_provider`] — offline `ProviderAdapter` streaming the warm-light batch;
//! * [`planner`] — provider selection + review-gated tool loop (dry-run only);
//! * [`media`] — render helper subprocess, scene JSON, image diff, file copies;
//! * [`state`] — `StudioState`: store, audit log, metrics, apply/undo orchestration;
//! * [`server`] — HTTP/1.1 routing, static/media serving, handlers.

#![forbid(unsafe_code)]

pub mod body;
pub mod config;
pub mod error;
pub mod media;
pub mod mock_provider;
pub mod planner;
pub mod prompt;
pub mod server;
pub mod state;
