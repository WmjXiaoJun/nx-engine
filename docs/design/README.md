# Design documents

These are copies of the workspace-root design documents, included in this repository so the design travels with the code:

- **`DESIGN_V4.md`** — **current design baseline** (P2 starting point): real status (implemented / interface / planned), corrected deviations from earlier designs, capability map for 13 engine subsystems, local LLM interface, model layer / Gateway, Studio v2, testing and roadmap.
- `DESIGN_V3.md` — product direction ("the LLM is the editor", no bloated editor).
- `DESIGN_V2.md`, `DESIGN_V1.md`, `DESIGN_V1_BEVY.md`, `DESIGN.md` — historical surveys / earlier drafts.
- `MODEL_LAYER.md`, `DECISIONS.md` — model-layer exploration and locked decisions; where they conflict with V4 (e.g. old DeepSeek model ids, local-first assumptions), **V4 is authoritative** (see V4 §1.4).

Path note: documents written in the workspace refer to `engine/docs/...`; inside this repository those paths are `docs/...`. Companion RFCs are in `docs/rfcs/0004-studio-operable-api.md` and `0005-local-llm-interface.md`.
