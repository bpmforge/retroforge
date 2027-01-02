# STATUS ledger — one line per merged ticket (see PLAYBOOK.md)

2026-07-06 W0-01 done — repo bootstrap: 16-crate workspace, CI, arch validator, SDLC docs, plan.json (39 tickets)

## 2026-07-15 — DESIGN-REVIEW GATE (arc P6): all passes complete, validators green, challenger recorded

**Arc:** P0 preflight → P1 review (44-gap register, docs/work/DESIGN_REVIEW.md) → P2 interrogations (R-x index) → Brad: fixture question → D-001 self-contained fixtures → Brad: "adopt all" → D-002..D-007 → P3 threading → P4 validators/ADRs/FAILURE_MODES/CONTRACTS (Ralph converged iteration 2) → P5 board completion (11 splits, stories linkage, hold flags) + fresh-agent challenger (17 findings, all closed same-day) → this gate. Board 39→64 tickets / 316→366 pts. Branch `review/design-review-hardening`, both remotes.

**Gate evidence (independent re-runs, this session):**
- re-ran independently: `node scripts/validate-plan.mjs` — 64 tickets · 366 pts · P1–P9 incl. WIP=1 territory law · claimable W0-02 W0-04 · held W5-04 W5-05 — OK, exit 0
- re-ran independently: `node scripts/validate-traceability.mjs` — 100/100 FR/NFR reachable · 33/33 stories covered (10 planning-ticket-only, listed) · 8 decisions · zero dangling refs — OK, exit 0
- re-ran independently: `cargo fmt --check && cargo clippy --workspace -- -D warnings && cargo test --workspace && scripts/validate-arch.sh` — pinned 1.94 toolchain, 31 suites, arch OK — exit 0
- Challenger verdicts: validators/counts/split-integrity/done-immutability CONFIRMED; ownership claim CONTRADICTED with ~17 findings (Alter Ego half-owned incl. a reviewer-introduced misquote of D-001; breakpoint engine, trace/audio viewers, FM-01/FM-13, 5 all-of-the-set failures, 2 hollow links) — all closed same-day (commit faadf90); re-verified green after closure.

**Accepted residuals (listed, never silently waived):**
- 10 late-phase stories (E8-S2, E9-S1/S2, E10-*, E11-S1, E12-*) covered only by planning tickets W7-01/W8-01/W9-01 — real coverage lands at phase-entry expansion; the validator now reports this class explicitly.
- NFR-007 SAFETY-comment enforcement rides workspace lint config (clippy undocumented_unsafe_blocks) + W1-01a acceptance, not a dedicated ticket.
- docs/work/telemetry.jsonl's 2026-07-07 validate-ux-spec failure is unknowable (validators never existed in-repo) — superseded by the in-repo suite (G-36).
- 247+ todo-overlap write-scope pairs are legal under WIP=1 (P8 informational count); revisit only if parallel executors are ever introduced.
- Alter Ego PD status is an informal source-zip claim (RISKS R-16 residual).

**Board:** 64 tickets / 366 pts · statuses 1 done / 63 todo · vetoable decisions D-001..D-006 (Brad may veto any individually).

2026-07-15 review arc MERGED to main (92cc3ce), both remotes; validators re-verified green post-merge. Resume point for implementation sessions: docs/work/HANDOFF.md (claimable: W0-02, W0-04).

2026-08-02 W0-02 done — rf-cart iNES/NES2.0/SNES parsing + RA-convention normalized CRC32/MD5/SHA-1/SHA-256 (+raw hash for diagnostics); typed CartError, no panics on malformed input. workspace: 47 passing (rf-cart 33). Gate re-run independently by conductor: fmt/clippy(--all-targets)/test/arch/plan/traceability all exit 0. Deps added: sha2+sha1+md-5 0.11, crc32fast 1.5 (TECH_STACK §2 row updated; RustCrypto 0.11 drops LowerHex on digest output — hex shim in hash.rs).

2026-08-02 W0-04 done — rf-core-api traits v0: EmulatorCore/CoreSink/StateView/CoreEvent/InputFrame/Step per ARCHITECTURE §5; indexed PpuPixel carries palette_index+layer+sprite_id+priority+dropped_by_limit (full FR-CORE-004 set, incl. the flag W3-05 consumes); EventMask is a dep-free u32 newtype with const contains. ZERO dependencies. Cartridge layering resolved by a local CartImage<'a> borrow (rf-core-api may not depend on any rf-* crate); event_mask exposed via existing CoreConfig rather than a new trait method, so the §5 method set is unchanged. workspace: 61 passing (rf-core-api 15). Gate re-run independently by conductor: all six exit 0.

2026-08-02 W0-03 done — rf-harness: manifest fetcher (mirror-list schema per FM-14, sha256 on artifact not per-mirror), blargg $6000/$6004 protocol vs rf-core-api traits + mock (no core exists yet, by design), golden-frame hash helper, accuracy-table JSON with raw/effective split and waiver expiry (injected `today`, no SystemTime). workspace: 114 passing (rf-harness 54). Gate re-run independently by conductor: all six exit 0. NFR-006 verified: no binaries added, /roms/ gitignored, zero ROM files tracked. Residuals: Holy Diver Batman + blargg spc_timing have no manifest entry (blocked-with-evidence in manifest header); 65816 + PeterLemon carry honest TODO- placeholders, never fabricated hashes; default fetch pulls a 446MB archive — size this before CI wiring.

2026-08-02 W0-05 done — rf-state .rfstate TLV container: RFST header (magic/version/console/flags/rom_sha256/emu_version/timestamp) + zstd chunk body, bincode 2 payloads, tag registry with required-core-set enforcement. workspace: 151 passing (rf-state 34), 1 ignored (fixture regenerator, by design). Gate re-run independently by conductor: all six exit 0. Hardening beyond ticket: decompression-bomb cap at 64 MiB (wire format carries no decompressed-size field) and oversized-len rejection before allocation, both tested. Determinism trap closed: timestamp/emu_version excluded from state_hash, proven by a test that also asserts bytes DIFFER so the hash-equality cannot pass vacuously. FOLLOW-UP: SAVE_STATES.md §2 now records the two wire encodings W0-05 had to choose (emu_version u16-length-prefix cap 128; timestamp u64 LE Unix-seconds) — public commitments under NFR-008.

2026-08-02 W0-06 done — cargo-deny licence gate (NFR-011): deny.toml allowlist (9 SPDX ids), zstd-sys dual BSD-3/GPL-2 elected to BSD-3 via [[licenses.clarify]] with a source-computed XxHash32 license-file hash, THIRD-PARTY-NOTICES at root, CI step pinned to cargo-deny 0.20.2 (in-job cargo install, NOT the Embark Docker action — its musl image would run an untested rustup resolution against the 1.94 pin). Tree licences today: MIT (55), Apache-2.0 (50), BSD-3-Clause (1, elected), Unicode-3.0 (1, per-crate exception). Gate proven non-vacuous INDEPENDENTLY by conductor: removing MIT+Apache-2.0 from the allowlist yields exit 4 with 161 rejections. workspace: 151 passing, unchanged (no crates touched). OPEN: NFR-011 does not enumerate Unicode-3.0 (required transitively by unicode-ident via serde_derive); scoped as a per-crate exception rather than silently widening the allowlist — needs Brad to amend or ratify.

2026-08-03 W1-01a done — rf-nes 6502: all 151 official opcodes, cycle-stepped (every bus read/write/dummy issued in hardware order, not execute-then-add-N). SingleStepTests nes6502: 1,510,000/1,510,000 cases pass — state + RAM + bus trace compared operation-for-operation + Cpu::step cycle count. Zero unsafe. criterion bench (cpu_step_lda_immediate ~2.0ns, cpu_step_loop_body ~2.6ns). workspace: 154 passing with vectors ABSENT (tests skip cleanly via RF_NES6502_VECTORS). Conductor verification: full gate re-run vectors-absent (all six exit 0); then vectors run INDEPENDENTLY by conductor after overwriting 4 opcode files (a9/bd/9d/20 — incl. the abs,X dummy-read cases) with fresh bytes from the pinned upstream commit, doubling as an anti-tamper check — 1,510,000 still passed. NFR-006 verified: 1.2GB of vectors in gitignored roms/, zero bytes tracked. OPEN: rom-manifest sha256 for singlestep-nes6502 does not match what codeload serves (GitHub generated archives are not byte-stable) — fetch fails closed; needs a manifest fix. NOTE: Cpu::step is instruction-granular; per-cycle PPU/APU interleaving is intended to come from the CpuBus impl ticking chips inside read/write (W1-02) — additive per the agent, but verify against DMC DMA mid-instruction stalls.

2026-08-03 W1-01b done — rf-nes 6502 complete: all 256 opcodes (151 official + 105 unofficial) pass nes6502 vectors, 2,560,000/2,560,000 cases, state + RAM + full bus trace. Unstable ops (ANE/LXA magic $EE, SHA/SHX/SHY/TAS reg&(base_hi+1) with page-cross address corruption, LAS) use vector-pinned constants, exposed via Cpu::unstable_op marker for W1-03 trace logger (marker, NOT a logger — conductor ruling, W1-03 owns the format). Interrupts: NMI edge-latch, IRQ level+I-mask, penultimate-cycle polling, BRK-hijacked-by-NMI; lines reach CPU via CpuBus::nmi_line()/irq_line() default methods so existing mock buses compile unchanged. 4 nesdev-derived interrupt tests. Zero unsafe. workspace: 162 passing with vectors ABSENT. Conductor verification: gate re-run vectors-absent (all six exit 0), then vectors run independently — 2,560,000 pass confirmed. Documented divergences: hijack detection is hold-or-latched not sub-cycle-pulse-precise; a JAM CPU is recoverable by NMI/IRQ here (real hardware needs RESET).

2026-08-03 W0-07 done — manifest [[git_artifact]] kind (integrity via commit SHA, not sha256) replaces the broken singlestep-nes6502 codeload-zip entry with a pinned-commit sparse `git` checkout, singlestep-nes6502-src; fetch_git_artifact never deletes/re-clones an existing checkout (verified live against the real 1.2GB roms/nes/singlestep-nes6502-src clone — short-circuits on a matching rev-parse HEAD, zero mutation). New rf-harness->rf-nes dependency (exempted "test harness" rule) backs a second, independent nes6502 vector runner (rf-nes internals are private across the crate boundary and crates/rf-nes/** is out of scope, so this is a peer of vectors.rs, not a wrapper) — refuses to emit evidence unless all 256 opcode files are found. scripts/local-gate.sh generated REAL evidence at docs/evidence/local-gate.json: 256 opcodes, 2,560,000/2,560,000 cases pass, retroforge_commit ce97f62, tree_clean true. scripts/validate-evidence.mjs (CI, reads only the evidence JSON + git history, never fetches vectors) checks presence/staleness (git rev-list + merge-base --is-ancestor, never timestamps)/clean-tree; a hand-built shallow clone proved the shallow-repository guard fires and blocks the gate before the staleness commands could silently degrade (the RF-L-08 trap this ticket exists to close). ci.yml: fetch-depth 0 + new validate-evidence step. docs/TESTING.md §4: Tier A-local classification + evidence protocol, corrected pass criteria to "100% of all 256 opcodes" (was stale). workspace: 185 passing (rf-harness 69). NOTE: the implementation commit's message miscounted the workspace total as 253 — corrected here; 185 is the verified number (re-derived by summing every `cargo test --workspace` "N passed" line). HANDOFF: crates/rf-nes/src/cpu/tests/vectors.rs's module doc still documents the now-retired singlestep-nes6502 id and its hash-mismatch bug as unfixable-in-scope — both are stale post-W0-07 (the id no longer exists; the bug is fixed) but crates/rf-nes/** is outside this ticket's write scope. docs/work/HANDOFF.md line ~106 has the same stale reference.

2026-08-03 W0-07 conductor verification — re-ran the full gate INDEPENDENTLY, not on the agent's word (RF-L-08): fmt 0 · clippy --workspace --all-targets -D warnings 0 · cargo test --workspace vectors-ABSENT 0 (185 passed / 0 failed / 1 ignored — matches the agent's corrected count) · validate-arch 0 · validate-plan 0 · validate-traceability 0 · validate-evidence 0. The 2,560,000 evidence claim was cross-checked against the OTHER implementation: rf-nes's own vectors.rs reports 1,510,000 official (151 opcodes) + 1,050,000 unofficial (105) = 2,560,000 across 256 opcodes, corroborating rf-harness's peer runner exactly. Shallow-clone guard re-proved independently (git clone --depth 1 --no-local, evidence file PRESENT in the clone so not a vacuous missing-evidence pass) → exit 1 with the specific shallow message. Staleness re-proved two ways: synthetically (doctored retroforge_commit to the parent of the last rf-nes/cpu touch → exit 1, restored → exit 0) and then for REAL — the vectors.rs doc fix below tripped the gate unprompted, which is the strongest evidence it works. Both HANDOFF items the agent flagged are now closed: vectors.rs's stale module doc fixed in 76a32d6 (doc-only, PLAYBOOK small-fix rule) and HANDOFF.md rewritten. Evidence regenerated after that doc change and re-pinned to 76a32d6. KNOWN DEBT (not blocking): rf-harness's nes6502_evidence.rs + vector_json.rs is a ~23 KB peer implementation of rf-nes's vectors.rs + json.rs, forced by rf-nes's test code being #[cfg(test)]-gated and out of scope. Both agree exactly today; nothing mechanically prevents future drift. Follow-up ticket should promote one runner to a shared non-test module.

2026-08-03 W1-02 done — rf-nes system bus (`crate::system::NesBus`): full nesdev memory map (RAM mirrored every $800 through $1FFF; PPU regs mirrored every 8 bytes through $3FFF, only OAMADDR/OAMDATA implemented, rest an explicit open-bus stub; APU/test regs stubbed; cartridge PRG RAM at $6000-$7FFF; NROM PRG at $8000-$FFFF via `% prg_rom.len()` mirroring, proven for both 16 KiB (mirrors both halves) and 32 KiB (mapped straight through) images). NROM loads via `rf_cart::Cartridge::load` + our own PRG/CHR slicing (rf-cart hands back header metadata only); mapper != 0 rejected by rf-nes even though rf-cart's header parser already accepts 1-4. OAM DMA ($4014): 513/514-cycle stall (1 dummy + 0-or-1 align + 256 get/put pairs) computed and ticked entirely inside `NesBus::write`, proven for both cycle-parities with an explicit precondition assertion on `master_cycle`'s parity (anti-vacuous-test guard) plus a differ-by-exactly-1 check; 256 bytes proven to land in OAM in source order, honoring/advancing a pre-set OAMADDR. Controller strobe ($4016/$4017): full 8-bit A/B/Select/Start/Up/Down/Left/Right read order plus its bitwise complement, continuous-reload while strobed high, 1→0-transition-latches (verified by changing buttons between latch and read-out), post-8th-read stuck-at-1, $4016 write reaching both controllers, $4017 write going to the APU stub not controller 2. Open bus modeled as a real last-driven-byte latch (not a hardcoded $40) — documented divergence from the address-high-byte quirk. Master-clock seam HELD: `master_cycle` lives in and is ticked only inside `NesBus::read`/`write`; an integration test proves `Cpu::step`'s returned cycle count agrees with the bus's own delta outside DMA, and a second proves DMA's 513/514 stolen cycles are added purely inside one `write` call with zero `Cpu` API involvement — never summed from `step()`'s return. Mapper trait from EMULATION_CORES.md §2.4 deliberately NOT built (NROM has zero registers, no second mapper ticket exists yet, `MapperBus`/`BusValue`/`MapperState` don't exist anywhere) — NROM read/mirroring inlined instead; next mapper ticket should extract a trait from two real implementations. R-15 fix in passing: rf-nes's Cargo.toml/lib.rs/cpu/bus.rs no longer claim "consumes rf-core-api only" (already false; now describes the real rf-cart dependency and points at `NesBus`). No reset-vector sequence built (out of this ticket's acceptance; `cpu.pc` set directly in tests) — W1-03 (nestest) needs to scope that. Zero unsafe. workspace: 213 passing with vectors ABSENT (rf-nes 40, up from 12); same 40/vectors-present with the real 2,560,000-case suite. Full gate green: fmt/clippy(--all-targets, -D warnings)/test/arch/plan/traceability/evidence all exit 0. Evidence regenerated via scripts/local-gate.sh (this ticket's cpu/bus.rs doc-only edit touches the evidence gate's covered path) — see commit trailer for the refreshed retroforge_commit pin.

2026-08-03 W1-02 conductor verification — full seven-command gate re-run INDEPENDENTLY (RF-L-08, not on the agent's word): fmt 0 · clippy --workspace --all-targets -D warnings 0 · cargo test --workspace vectors-ABSENT 0 (213 passed / 0 failed / 1 ignored, matching the agent) · validate-arch 0 · validate-plan 0 · validate-traceability 0 · validate-evidence 0. THE DMA SEAM HELD, verified structurally rather than by report: master_cycle is mutated only inside crates/rf-nes/src/system/mod.rs (CpuBus::read, CpuBus::write, run_oam_dma) and `grep -rn 'stall|dma' crates/rf-nes/src/cpu/` returns nothing at all — the CPU has no knowledge of DMA, so W1-02 was an addition and not the rewrite HANDOFF's risk note feared. OAM DMA costs re-derived independently against nesdev (1 dummy + 0-or-1 get/put alignment + 256 pairs = 513/514) and the tests assert master_cycle parity as an explicit PRECONDITION before triggering DMA, so neither branch can silently be exercised twice; OAMADDR wrap covered too. Evidence gate fired for real a second time (the cpu/bus.rs doc fix tripped it) and was regenerated on a clean tree — the covered-path mapping is correctly narrow: system/** changes do NOT invalidate nes6502 evidence, since the vector tests drive their own RecordingBus, not NesBus. Two documented deferrals routed to the tickets that inherit them: reset/power-on sequence -> W1-03 (nestest CYC alignment + the DMA phase anchor), mapper trait extraction -> W2-02, whose write_scope was ALSO self-blocking (mappers/** could never touch the inline NROM in system/mod.rs) and has been fixed with exact paths.

2026-08-03 W1-03 done — nestest golden trace match: `Cpu::power_on` (cpu/mod.rs) burns the real 7-cycle reset/power-on bus sequence (2 dummy fetches + 3 phantom stack-pointer reads + $FFFC/$FFFD vector fetch), closing W1-02's deferred reset gap; `rf_nes::trace::format_trace_line` (new crates/rf-nes/src/trace.rs) renders nestest.log-format lines from `Cpu` state + a new side-effect-free `NesBus::peek`, deriving the PPU column arithmetically from CYC alone (scanline=(cyc*3)/341, dot=(cyc*3)%341 — no PPU built or stubbed, per ticket instruction). Full-line byte-exact match achieved over all 8991 real nestest.log lines (register/CYC half AND disassembly half) — the one non-obvious finding: nestest's disassembly annotations for write-only/internal APU registers ($4004-$4007, $4015) always show "= FF" regardless of true prior bus state (verified: not explained by our open-bus tracking, and nesdev.org/wiki/APU confirms $4015 reads disconnect the external bus entirely), so `NesBus::peek` (disassembly-only) returns a fixed $FF for the $4000-$4015/$4018-$401F stub range, distinct from `read_untimed`'s real open-bus latch used for actual emulation — documented in-code and in TESTING.md §4, not a curve-fit (verified against the real log, not hand-picked). nestest registered as the second Tier-A-local suite (rf_harness::nestest_evidence peer runner, local-gate-evidence binary extended, scripts/local-gate.sh fetches/checks the ROM+log, scripts/validate-evidence.mjs gained a nestest row + staleness coveredPaths). workspace: 235 passing with vectors+nestest ROM/log ABSENT (same count present — skip-clean tests always report "passed"); rf-nes 57 (up from 40), rf-harness 74 (up from 69). Full gate green: fmt/clippy(--all-targets, -D warnings)/test/arch/plan/traceability all exit 0; evidence regenerated via scripts/local-gate.sh on a clean tree (see commit trailer for the refreshed retroforge_commit pin) — real run: nes6502 2,560,000/2,560,000 cases, nestest 8991/8991 lines, zero divergence.

2026-08-03 W1-03 conductor verification — full seven-command gate re-run INDEPENDENTLY (RF-L-08): fmt 0 · clippy 0 · cargo test --workspace 0 (238 passed / 0 failed / 1 ignored) · validate-arch 0 · validate-plan 0 · validate-traceability 0 · validate-evidence 0 (now 2 Tier-A-local suites: nes6502 2,560,000 cases + nestest 8991 lines). Result is FULL-LINE byte-exact 8991/8991, i.e. the disassembly column too, not just the FR-CORE-021 register columns. ANTI-TAMPER: a passing comparison and a vacuous one look identical from the outside, so the conductor corrupted the A: register on line 5001 of a copy of the golden log and re-ran — got exactly "8990 matched, 1 mismatched, first divergence at line 5001" and a FAILED test. The diff is real. SCRUTINIZED the one semantic judgment call (hardcoded $FF in NesBus::peek for the APU stub range): it holds — all five golden lines show "= FF" while A: on those lines is 02/3F/9A/FF/00, so open bus cannot explain a constant FF, and the change is confined to `peek` (trace annotation only) while `read_untimed` keeps its real open-bus latch. The PPU column is emitted from CYC arithmetic with no PPU built, as pre-flight established. FLAKE FIXED: the agent's two honestly-reported "non-reproducible" flakes were a real race — three copies of a tempdir() helper keyed on process::id()+nanos, but libtest runs tests in parallel threads sharing a pid, so a same-tick collision let one test's cleanup delete another's directory; added an AtomicU64 sequence to all three sites, 3 consecutive rf-harness runs green (82 each). Evidence covered-paths table deliberately excludes crates/rf-harness/** so the instrument is not part of what it measures — verified that reasoning is documented in the script.

2026-08-03 W1-04a done — PPU background: replaced `system::ppu_stub::PpuStub` with a real `crate::ppu::Ppu` (new `rf-core-api` dep, exempt from arch rule 1 as the shared contract crate). Loopy `v`/`t`/`x`/`w` implemented exactly per nesdev.org/wiki/PPU_scrolling's quoted pseudocode ($2000/$2005/$2006 write formulas, coarse-X/Y increment, hori(v)/vert(v) copies); `$2002` clears vblank+`w` (not sprite0/overflow, which only clear at the pre-render line's dot 1, per nesdev.org/wiki/PPU_registers "automatically cleared on dot 1 of the prerender scanline"); `$2007` implements the delayed-read buffer with the palette-bypass quirk (buffer refilled from `addr & 0x2FFF`, the common underneath-nametable-read approximation nesdev names but doesn't formula-ize). Fetch pipeline (nesdev.org/wiki/PPU_rendering dot diagram): NT/AT/pattern-lo/pattern-hi over 2-cycle-per-access 8-dot tiles, shift-register reload at dots 9,17,...,257,329,337 (nesdev's own quoted dot list, extended into the 321-336 prefetch window), coarse-X increment derived one dot earlier (8,16,...,256,328,336) since the dot-9 reload's NT fetch needs `v` already advanced; transparent (pattern=00) pixels forced to address 0 rather than `attr<<2|0` (the classic bug nesdev's "always $3F00" note calls out). `palette_index` is a **public commitment**: the resolved 6-bit palette-RAM *value* at render time, not the 0-31 address — snapshot-immune to mid-frame palette writes, binding for W1-04b/W3-xx. `CoreSink` emission: `Ppu` buffers completed scanlines in a queue preallocated for one frame (240 rows) but NOT capped — an undrained second frame accumulates to 480 rather than silently dropping the first (tested) — and `NesBus::drain_video(&mut dyn CoreSink)` flushes it — decoupled from `Ppu::tick` because `CpuBus::read`/`write` have no sink parameter by design. Criterion 3 is tested past the trivial backdrop-only case too: a uniform-nametable/uniform-attribute/uniform-pattern fixture proves a real palette-RAM value + `Background(0)` layer resolve correctly once the pipeline's ~16-pixel warm-up passes, and a second fixture proves a transparent (pattern=00) pixel under a non-zero attribute reads the universal backdrop, never `attr<<2|0`. Bus seam: added one `tick_master(cycles)` helper (the only place `master_cycle` is now mutated) which also ticks the PPU 3 dots/cycle, including through OAM DMA's stolen cycles — `crates/rf-nes/src/cpu/` still has zero PPU/tick references (grep-verified), seam intact. NESTEST CANARY: re-confirmed 8991/8991 byte-exact after the swap (real fetched ROM/log) — the real nestest.log has zero `$20xx`-`$3Fxx` operand lines (grep-verified), so the PPU register path is provably never exercised by it; `NesBus::peek`'s new PPU arm calls a side-effect-free `Ppu::peek_register` (mirrors the existing `Controller::peek_bit`/`read_bit` split) rather than the real, side-effecting `read_register`, so `peek`'s no-side-effects contract holds unchanged — no `peek` semantics changed, so the canary's premise (peek's `$FF` APU-stub arm) is untouched. Scope fence (all explicitly deferred, documented in `crate::ppu`'s module doc): sprite evaluation (W1-05a); odd-frame dot-339 skip and VBL/NMI edge-suppression timing, i.e. `ppu_vbl_nmi` (W1-04b/W1-05b per conductor brief) — `NesBus::nmi_line`/`irq_line` stay at the `CpuBus` default, deliberately not wired to the new (real but edge-unverified) vblank/NMI-enable state; catch-up scheduling + the CI diff EMULATION_CORES.md §1 requires against lock-step (explicit debt, lock-step-only built here); Mapper trait/CHR banking (next mapper ticket, W1-02 precedent — CHR is a flat `Vec<u8>` mapper-0 owns directly). Zero `unsafe`. cpu_step bench unaffected (drives its own `FlatBus` mock, never `NesBus`). workspace: 281 passing / 0 failed / 1 ignored, same with `RF_NES6502_VECTORS` pointed at a nonexistent path and nestest ROM/log moved aside and restored; rf-nes 103 (up from 57). Full gate green: fmt/clippy(--all-targets, -D warnings)/test/arch/plan/traceability all exit 0; evidence regenerated via scripts/local-gate.sh on a clean tree (see commit trailer for the refreshed retroforge_commit pin).

2026-08-03 W1-04a conductor verification — full seven-command gate re-run INDEPENDENTLY (RF-L-08): fmt 0 · clippy 0 · cargo test --workspace 0 (281 passed / 0 failed / 1 ignored; rf-nes 57 -> 103) · validate-arch 0 · validate-plan 0 · validate-traceability 0 · validate-evidence 0. REGRESSION CANARY CLEAR: conductor ran the nestest suite itself — 8991/8991 byte-exact, unchanged after the real PPU replaced W1-02's stub. The agent's structural reason was independently confirmed and is stronger than claimed: nestest.log contains ZERO $2000-$3FFF operands at all, so the golden trace cannot be sensitive to the PPU register path. SEAM INTACT AND IMPROVED: comment-stripped grep finds no PPU reference anywhere in crates/rf-nes/src/cpu/, and master_cycle now has a single mutation site (tick_master) versus eight in W1-02. MUTATION-TESTED, because this ticket has no test-ROM oracle and green unit tests prove little alone: mutating the real coarse-X wrap (== 31 -> == 30) made coarse_x_increment_wraps_at_31_and_flips_horizontal_nametable FAIL, and restoring returned green — the scroll tests bite. (A first mutation attempt hit line 162 and caught nothing; that line is a doc comment quoting nesdev pseudocode verbatim, which in this file looks identical to the code it documents. Mutate code, then confirm you mutated code.) The agent self-disclosed two defects an advisor review caught before it reported done — criterion 3's non-backdrop path had zero coverage in its first commit, and a "cap 240" claim was false (Vec::with_capacity is a hint, not a bound) — both fixed in 6f5f9fd with tests, and both confirmed present by the conductor. GENUINELY UNVERIFIED, routed to W1-04b: the shift-register pipeline's exact latency across a scanline boundary (which pixel first shows which tile); W1-04a's tests skip pixels 0-15 as they start with no pre-render prefetch. Three derived-not-quoted nesdev facts also routed there for re-validation.

2026-08-03 W1-04b done — PPU frame-timing edges + golden frame, the oracle W1-04a never had. HEADLINE: W1-04a's shift-register/reload pipeline is CORRECT — a new tick-driven test (ppu/tests/frame_timing.rs) starts from `Ppu::new`'s real pre-render-line position (no mid-scanline poke), ticks through the pre-render line's real dots 321-336 prefetch into scanline 0, and pixels 0-15 land on the exact tiles the nametable names; the synthetic-ROM golden frame (below) independently confirms this across a full 256x240 frame. Found instead, while building that golden frame: a genuine, independent bug in W1-04a's `write_scroll` (ppu/scroll.rs) — the second `$2005` write's clear-mask was `0x8FFF`, which fails to clear `t`'s coarse-Y bits (5-9) before OR-ing new ones in, so a scroll-reset sequence starting from a nonzero `t` (e.g. right after pointing `$2006` at a palette address, as any real init routine and this ticket's fixture both do) leaves stale coarse-Y bits behind; invisible in every pre-existing test because they all started from `t=0`, where OR and replace agree. Re-derived the correct mask (`0x8C1F`) against nesdev.org/wiki/PPU_scrolling's literal second-write diagram (fetched live, not from memory), added a regression test that fails without the fix, and confirmed by reverting the one-line fix and re-running the golden-frame test: it fails with a precise `pixel (144, 0): expected ... got ...` diagnostic, then passes again once restored — the fixture demonstrably discriminates. Odd/even-frame idle-dot skip implemented (`frame_is_odd` field, `advance_counters`): dot 339 of the pre-render line jumps straight to (0,0) on odd frames with rendering enabled (dot 340 never happens), verified both directions (skip fires / doesn't fire without rendering enabled) plus an end-to-end 3-frame dot-count check (341*262, then one less, then back to 341*262). Golden frame (`crates/rf-harness/tests/golden_frame_bg.rs`): a synthetic NROM built from a hand-assembled 6502 program (LDA #imm / STA $abs / JMP $abs only — no branches, no relative-offset arithmetic to get wrong) that pokes 960 nametable bytes, 64 attribute bytes, and 16 palette bytes through the real $2006/$2007 protocol; the expected 256x240 frame is computed analytically (`tile_index(row,col) = row*37 + col*7 + 11 mod 256`, both 37 and 7 coprime with 256, so no two of the fixture's rows/columns collide) rather than by running the emulator and saving whatever came out — a one-tile shift or a wrong tile at a scanline-row boundary changes the expected value instead of aliasing to another valid answer. Compared pixel-by-pixel (exact mismatch location on failure) and via `rf_harness::hash_frame_palette_indices` (reused, no second hashing impl), plus a same-hash check across two consecutive captured frames (odd/even parity must not change a static scene's pixels). Deliberately NOT added to scripts/validate-evidence.mjs — fully synthetic, no gitignored ROM, runs in ordinary CI. Re-validated the three facts W1-04a derived rather than quoted (coarse-X-increment dots, attribute-quadrant bit-shift, `$2007` buffer refill via `addr & 0x2FFF`) — all three exercised correctly by the golden frame, no changes needed. workspace: 288 passing / 0 failed / 1 ignored (rf-nes 103 -> 109: +1 scroll-mask regression test, +5 frame_timing tests; rf-harness +1 golden-frame integration test), same with `RF_NES6502_VECTORS` pointed at a nonexistent path and nestest ROM/log moved aside and restored. NESTEST CANARY: re-confirmed 8991/8991 byte-exact, live re-run (ppu/** changes don't touch CPU code — as expected, unaffected). Full gate green: fmt/clippy(--all-targets, -D warnings)/test/arch/plan/traceability/evidence all exit 0 (evidence file untouched — ppu/** is not a covered path for the nes6502/nestest evidence, confirmed still passing).

2026-08-03 W1-04b conductor verification — full seven-command gate re-run INDEPENDENTLY (RF-L-08): fmt 0 · clippy 0 · cargo test --workspace 0 (288 passed / 0 failed / 1 ignored; rf-nes 103 -> 109) · validate-arch 0 · validate-plan 0 · validate-traceability 0 · validate-evidence 0. Nestest canary re-run by conductor: 8991/8991 byte-exact. Evidence correctly NOT regenerated — crates/rf-nes/src/ppu is deliberately outside every suite's covered-paths and nothing here affects nes6502 or nestest. THE ORACLE PAID FOR ITSELF: W1-04a's shift-register pipeline was CORRECT (the flagged one-tile-shift risk did not materialise — a new test drives the real dots 321-336 prefetch from the actual pre-render position and proves pixels 0-15 land right), but the golden frame caught a DIFFERENT genuine bug W1-04a had shipped — write_scroll's second-$2005 mask 0x8FFF fails to clear t's coarse-Y bits 5-9 before OR-ing, so a scroll reset from nonzero t left stale coarse-Y behind. Invisible to every prior test because they all started from t=0, where OR and replace agree. The conductor RE-DERIVED the correct mask independently from nesdev's second-write bit layout (keep coarse-X bits 0-4 + nametable bits 10-11 only) and got 0x8C1F, matching the fix, and confirmed 0x8FFF provably leaves bits 5-9 set. MUTATION-TESTED TWICE: reverting the mask fix made the golden-frame test fail; forcing the odd-frame skip condition false made both frame-timing tests fail; restored 288 green. THE GOLDEN IS ANALYTIC, NOT RECORDED — expected_pixel(x,y) is closed-form (tile_index = row*37 + col*7 + 11 mod 256, conductor verified gcd(37,256)=gcd(7,256)=1 so nothing aliases) and the file holds ZERO hash constants, so it cannot have been fitted to buggy output. That was the specific failure mode this ticket was briefed against, and it held.

2026-08-03 W1-05a done — PPU sprites: secondary OAM evaluation, the 8-sprite limit, and the buggy overflow-flag diagonal scan, plus BG/sprite compositing (new `crates/rf-nes/src/ppu/sprites.rs`). RULING APPLIED (Brad, this ticket's pre-flight): the sink stays accuracy-exact — `PpuPixel::dropped_by_limit` is always `false` on the NES path (a limit-dropped sprite is simply never copied into `secondary_oam` in the first place, so it never reaches `output_pixel` to be flagged); `rf-core-api/src/video.rs`'s doc was pre-corrected by the conductor and left untouched. Evaluation modeled as two buffers per nesdev.org/wiki/PPU_OAM's "sprite data is delayed by one scanline" fact: `evaluate_sprites` (dot 65, visible lines only) fills `secondary_oam` using the CURRENT scanline as the in-range comparison; `load_sprite_units` (dot 257, visible AND pre-render — the same window `OAMADDR` resets to 0 in) LATCHES each found sprite's CHR pattern bytes (not a re-derived row at arbitrary render time — advisor caught that this only holds if rendering stayed continuously enabled since the preceding scanline) into `active_sprites`, read by the scanline that follows; pre-render's dot 1 unconditionally clears both buffers, which is what makes scanline 0 render zero sprites without a special case. Overflow bug: nesdev's numbered algorithm (wording normalized, retrieved 2026-08-03 — NOT claimed verbatim, two independent fetches of the live page returned different numbering) implemented so a miss during the post-8-found search increments BOTH n and m (m wrapping mod 4, never reset) — cross-checked against nesalizer's `oam_addr = ((oam_addr+4)&0xFC)|((oam_addr+1)&3)`. Two discriminating unit tests prove the actual bug, not a "9th sprite exists" shortcut: a false-negative (a genuine 9th in-range sprite's real Y byte is skipped because the drift has m=1, not 0, by the time n reaches it) and a false-positive (a misaligned tile byte numerically in-range sets the flag despite no real 9th sprite) — both fail against a naive "always check real Y" implementation (verified by deliberately substituting it and re-running). MUTATION-TESTED five ways before closing (cutoff removed, overflow scan naive'd, OAMADDR reset disabled, sprite-vs-sprite priority reversed — each confirmed to fail exactly the tests designed to catch it, then restored clean; diff'd byte-identical against a pre-mutation backup after each restore). Oracle (criterion 1 has no test ROM until W1-05b, W1-04a's exact prior position): `crates/rf-harness/tests/golden_frame_sprites.rs`, a synthetic-NROM fixture in the `golden_frame_bg.rs` style — 10 sprites via real $2003/$2004 writes (OAMADDR ends non-zero, the ticket's own trap), closed-form `expected_pixel_at_target_row(x)`, zero hash constants. Three specific pixels a bug changes instead of aliasing: x=50 (two in-limit sprites overlap — wrong priority flips the value), x=150 (an in-limit sprite is overlapped by the dropped 9th — wrong cutoff flips the value), x=200 (only the dropped 10th covers it — any leak turns backdrop into a sprite color). All three independently confirmed to fail under the matching mutation above. Also asserts `bus.peek(0x2002)&0x20` (overflow flag, straightforward for this fixture's genuinely-in-range 9th sprite) and frame-to-frame hash stability via `find_first_divergence`. Sprite-0 hit (STATUS_SPRITE0_HIT) untouched, left for W1-05b. workspace: 305 passing / 0 failed (rf-nes 111 -> 125: +14 `ppu/tests/sprite_evaluation.rs`, +2 `sprites.rs` inline; rf-harness +1 golden-frame integration test), same with `RF_NES6502_VECTORS` pointed at a nonexistent path and nestest ROM/log moved aside and restored. CANARIES: nestest 8991/8991 byte-exact (unchanged — ppu/** doesn't touch cpu/**); `golden_frame_bg.rs` (W1-04b's background oracle) unchanged and still green — sprite work did not perturb background rendering. Full gate green: fmt/clippy(--all-targets, -D warnings)/test/arch/plan/traceability/evidence all exit 0. STALE DOC FLAGGED FOR THE CONDUCTOR, NOT FIXED (out of write scope): `docs/design/EMULATION_CORES.md` §2.2 lines 72-73 still say "in Enhanced mode the scanline emit includes dropped sprites" — superseded by this ticket's ruling; only `rf-core-api/src/video.rs` was corrected at the source.

2026-08-03 W1-05a follow-up — self-review (advisor pass) before handoff caught two real issues in the just-committed work, fixed here: (1) `golden_frame_sprites.rs`'s overflow-flag assertion was VACUOUS — `Ppu::new`'s zero-filled OAM left primary indices 10-63 at Y=0, which is trivially "in range" at scanline 0, so phantom sprites already tripped `STATUS_SPRITE_OVERFLOW` before the fixture's real 9th sprite was ever evaluated; the assertion would have passed even with the real 8-sprite-cap code deleted (confirmed: stubbing `evaluate_sprites`'s phase 2 with `if false && ...` left it passing). Fixed by filling all 54 unused primary-OAM entries with `$FF` (never in range for any scanline) via a real `$2003`/`$2004` two-pass write (fill first at OAMADDR=40, then the 10 real sprites last at OAMADDR=0, so OAMADDR still ends non-zero — the ticket's trap, now satisfied for a real reason instead of an accidental one); the same `if false` stub now correctly fails ONLY the overflow assertion, pixels unaffected — re-verified. Also switched from a single post-hoc peek to periodic sampling across the run, since the flag legitimately clears every pre-render dot 1 and a single fixed-step peek could land in that window by chance (did, once, during this fix). (2) `load_sprite_units`'s row computation (`self.scanline - sprite.y`) assumed `evaluate_sprites` had just run on the same scanline; if rendering is toggled off between dot 65 and back on before dot 257 of a visible scanline (a normal mid-frame raster-effect pattern), that invariant doesn't hold — `secondary_oam` is stale from an earlier scanline, and the row could be `>= height` (wrong CHR address, `pattern_lo==pattern_hi`) or `sprite.y > self.scanline` (`u16` underflow) — silently wrong pixels, the exact W1-04a failure shape. Fixed with a one-line `sprite_in_range` re-check before latching (skip, don't crash or misdraw, on failure); no oracle exists for this specific mid-scanline-toggle case, so it's asserted defensively rather than test-covered — noted here rather than left silent. Re-ran the full seven-command gate after both fixes: fmt 0 · clippy(--all-targets, -D warnings) 0 · test 0 (305 passed / 0 failed, same with vectors absent and nestest moved aside) · arch 0 · plan 0 · traceability 0 · evidence 0. Canaries unchanged: nestest 8991/8991, `golden_frame_bg.rs` green.

2026-08-03 W1-05a follow-up 2 — conductor's own independent mutation pass found a THIRD gap, more severe than either of the first two: `sprites.rs`'s sprite/background priority resolution (`output_pixel`'s `s.behind_background` branches, the attribute-byte bit 5 decision) had ZERO test coverage that actually exercised it. Mutating `behind_background: sprite.attr & 0x20 != 0` to `== 0` (inverting front/behind) passed the full workspace suite — 305/305, unchanged. Root cause: the one existing test for this (`priority_bit_puts_the_sprite_behind_an_opaque_background_pixel`) evaluated its sprite at scanline 0 and checked the render at scanline 0 too — but `sprites.rs`'s own one-scanline pipeline delay means scanline 0 NEVER renders any sprite (no evaluation happens on the pre-render line to populate it), so `active_sprite_count` was 0 for the entire scanline the test checked, and the mutated branch was never even reached. The SAME failure class the ticket's own W1-04a-lesson warns about (start-from-zero-state hides bug classes) and the SAME class this agent had already caught once in the harness's overflow-flag assertion — priority resolution just wasn't on that mutation list. Fixed: (1) rewrote the rf-nes unit test as `priority_bit_full_truth_table_at_opaque_and_transparent_background`, evaluating on scanline 0 and checking the render on scanline 1 (the real delay, not a shortcut), covering all three truth-table cells that matter — front-over-opaque-BG (sprite wins), behind-over-opaque-BG (BG wins), behind-over-TRANSPARENT-BG (sprite still wins, since "behind" loses only to an opaque BG pixel, not unconditionally — the naive-implementation discriminator). Caught its own bug while writing it: the BG tile's CHR was only filled at row 0, but scanline 1 (where the sprites actually render) reads the tile's row 1 -- fixed by filling all 8 rows. (2) Extended `golden_frame_sprites.rs` with a "BG stripe": background rendering turned ON (previously off for the whole file) and the nametable made transparent everywhere except one tile column (x=112-119), where sprite 6 (repurposed from a plain anchor to a behind-priority sprite) now sits — the correct expected value there is the BG stripe's own color, not sprite 6's; `expected_pixel_at_target_row`/`expected_frame` extended to a real 2-input (BG opacity x sprite) priority table, still closed-form, still zero recorded hashes. Verified: with the fix reverted (mutation reapplied), `priority_bit_full_truth_table...` fails at the opaque-BG assertion, and `golden_frame_sprites.rs` fails at pixel (112, 100) (`left: 1, right: 5` -- sprite 6's color where the BG stripe's should be) -- both independently, both restored clean and diff-verified against the pre-mutation state afterward. Re-ran the full seven-command gate: fmt 0 · clippy 0 · test 0 (305 passed / 0 failed, same with vectors absent and nestest moved aside) · arch 0 · plan 0 · traceability 0 · evidence 0. Canaries unchanged: nestest 8991/8991, `golden_frame_bg.rs` green.

2026-08-03 W1-05a conductor verification — CLOSED AFTER ONE RETRY. Full seven-command gate re-run INDEPENDENTLY (RF-L-08): fmt 0 · clippy 0 · cargo test --workspace 0 (305 passed / 0 failed / 1 ignored) · validate-arch 0 · validate-plan 0 · validate-traceability 0 · validate-evidence 0. Canaries re-run by conductor: nestest 8991/8991 byte-exact, W1-04b background golden unchanged. Brad's accuracy-exact ruling implemented exactly (dropped_by_limit assigned false at both NES-path sites, tests assert it). THE RETRY: the agent mutation-tested six ways (evaluation, 8-sprite cutoff, overflow scan, OAMADDR reset, sprite-vs-sprite priority, golden cutoff) and caught its own vacuous overflow assertion — good work — but sprite-vs-BACKGROUND priority is a separate code path and had no live coverage. Conductor inverted `sprite.attr & 0x20 != 0` -> `== 0` (priority fully reversed, a game-breaking visible bug) and the entire suite still passed 305/0. Root cause was a VACUOUS test rather than a missing one: it evaluated sprites on scanline 0 and asserted on scanline 0, but the one-scanline evaluation delay means scanline 0 renders no sprites at all, so the behind_background branch was never reached. Fixed with a real 3-cell truth table asserted on scanline 1 — front+opaque BG -> sprite wins; behind+opaque BG -> BG wins; behind+TRANSPARENT BG -> sprite still wins (the cell that separates correct from a naive "behind = never show") — plus a background stripe added to the analytic sprite golden. Conductor re-applied the original mutation and confirmed it now FAILS at golden_frame_sprites pixel (112,100), then restored byte-identical. docs/design/EMULATION_CORES.md §2.2 corrected at the source: it still claimed Enhanced mode's scanline emit "includes dropped sprites", which the ruling makes impossible.

2026-08-03 W1-05b done — PPU sprite-0 hit + VBlank/NMI wiring, plus TWO blockers found and resolved beyond the conductor's pre-flight (RF-D-002 self-blocking-scope pattern, sixth occurrence). Sprite-0 hit (`sprites.rs::output_pixel`): reuses `background_pixel`/`sprite_pixel`'s ALREADY-masked opacity for both the x=255 exclusion and nesdev's "either left-8 bit clear suppresses" rule, so both fall out of one `x != 255 && bg_addr.is_some() && sprite.oam_index==0` check rather than duplicated logic; priority-blind by construction since `sprite_pixel`'s search never consults `behind_background`. NMI (`Ppu::nmi_line`, `NesBus::CpuBus::nmi_line`): a pure `$2000.7 AND $2002.7` level, forwarded straight through — the CPU's existing W1-01b edge-detector turns that level into "retriggerable by toggling NMI_output during VBlank" for free, verified at the level layer (toggle-while-set test). VBlank-read suppression (`scroll.rs::read_status`, `suppress_vblank_this_frame`): the reachable half of nesdev's $2002-read race — a read landing exactly one PPU dot before the set (scanline 241 dot 0, given this crate's tick-AFTER-register-read ordering) latches a per-frame flag that skips the set entirely, reset each pre-render dot 1. BLOCKER 1 (criterion 1, NOT flagged by conductor pre-flight): tagging `sprite_hit_tests` as blargg's `$6000` protocol was wrong — verified against the real fetched `readme.txt` ("reports the result on screen and by beeping") and `source/runtime/validation.a` (zero `6000`/`DE B0 61` matches; a real RAM byte, `result = $f8`, instead) — empirically, all 11 ROMs timed out `TimeoutBeforeSignatureValid` every run under the wrong protocol. `blargg_evidence::run_ram_result` reads `$00F8` instead, with a "run the full frame budget unconditionally, read once at the end" design after an EARLIER "stable across 2 consecutive frame polls" heuristic produced false `Failed(2)`/`Failed(3)` results on every ROM (root cause, found by tracing `test_for_hit`'s real assembly: each sub-test's own error code sits in `result` for ~1 frame BEFORE that sub-test's check even runs, indistinguishable from genuine completion at that granularity). Once fixed: 11/11 real sprite_hit ROMs pass, including a from-behind-background hit (test code 3) and left-8/x=255 exclusions this ticket's own unit tests independently pin down (`sprite_zero_hit.rs`, 10 tests — two of which caught real bugs in the TESTS themselves during authoring: the x=255 isolation sprite also covered x=248-254, making the exclusion vacuous, and a custom single-opaque-column tile was only painted at CHR row 0 while the one-scanline delay renders row 1 — both fixed, not the implementation). BLOCKER 2 (criterion 2, MMC1, WAS conductor-flagged and pre-resolved): swapped the combined `ppu-vbl-nmi` artifact for the 10 real `rom_singles/` NROM ROMs per the pre-flight notes; all 10 fetched and sha256-verified clean. RESULT (investigated, not guessed — advisor explicitly redirected two theories back to measurement): 4/10 pass (`01-vbl_basics`, `03-vbl_clear_time`, `04-nmi_control`, `09-even_odd_frames`); 6/10 fail at a sub-CPU-cycle timing ceiling this crate's architecture cannot reach without CPU-crate changes (out of write scope) — `02-vbl_set_time`'s own table shows the suppression boundary landing one CPU cycle (3 PPU dots) earlier than the real ROM's expected table (verified two ways: disabling suppression entirely still fails a DIFFERENT way, proving it isn't simply "wrong logic"; and the "fails at row 03 instead of 04" signature matches another emulator author's independently reported symptom, forums.nesdev.org/viewtopic.php?t=17682), and `05/06/07/08` show the identical one-cycle-early signature; `10-even_odd_timing` fails separately and specifically at "Clock is skipped too late, relative to enabling BG" (sub-test 3 of 4; 2 and 4 pass), a plausible but NOT A/B-isolated write-side twin of the same ceiling. All 6 recorded as ticketed waivers (`crates/rf-harness/waivers.toml`, expiry 2026-11-01) with per-ROM justification, not silently dropped — `crate::ppu`'s module doc "Scope fence" section carries the full derivation. Evidence pipeline: `sprite_hit_tests`/`ppu_vbl_nmi` are the 3rd/4th Tier-A-local suites (`blargg_evidence.rs`, new — `run`/`run_ram_result`, both real-`NesBus`-driven since no `EmulatorCore` exists yet, both with their own hand-derived unit tests); `local_gate_evidence.rs` gained per-ROM `AccuracyRow`s (`run_suite`/`run_six_thousand_suite`/`run_ram_result_suite`) and per-suite JSON summaries; `validate-evidence.mjs` switched its per-suite check from `.find()` to `.filter()` (nes6502/nestest have one row each; these two have 10/11) plus expected-count anti-placeholder guards. `crates/rf-nes/src/ppu/tests/blargg_roms.rs` is the cargo-test peer (skip-if-`roms/`-absent): asserts sprite_hit_tests 11/11, and asserts only the 4 known-good `ppu_vbl_nmi` ROMs (a regression there is a real bug; the other 6 are reported, not asserted, so a future partial fix doesn't need this test edited). workspace: 330 passing / 0 failed (rf-nes 125 -> 146: +10 `sprite_zero_hit.rs`, +9 `nmi.rs`, +2 `blargg_roms.rs`; rf-harness 74 -> 78: +4 `blargg_evidence.rs`), same with vectors/nestest/these-ROMs all absent (`roms/` moved aside and restored) and with `RF_NES6502_VECTORS` pointed at a nonexistent path. CANARIES: nestest 8991/8991 byte-exact (re-run live after wiring NMI — the highest-risk canary per this ticket's own brief, since NMI is CPU-visible; unaffected, as expected, since nestest never touches `$2000-$3FFF`); `golden_frame_bg.rs` and `golden_frame_sprites.rs` (W1-04b/W1-05a's background/sprite oracles) both still green, unperturbed by the sprite-0-hit addition. Full gate green: fmt/clippy(--all-targets, -D warnings)/test/arch/plan/traceability/evidence all exit 0 (evidence regenerated on a clean tree; see commit trailer for the refreshed retroforge_commit pin). OUT OF SCOPE, FLAGGED NOT FIXED: `sprite_overflow_tests` almost certainly shares `sprite_hit_tests`' pre-`$6000` runtime and the same protocol mistag — noted in `tests/rom-manifest.toml` and `docs/TESTING.md` §4 for whichever ticket implements that suite.

2026-08-03 W1-05b conductor verification + Brad's ruling — CLOSED, with the ppu_vbl_nmi ceiling split into a new ticket W1-05c. Full seven-command gate re-run INDEPENDENTLY: fmt 0 · clippy 0 · cargo test --workspace 0 (330 passed / 0 failed / 1 ignored) · validate-arch 0 · validate-plan 0 · validate-traceability 0 · validate-evidence 0 (now FOUR Tier-A-local suites: nes6502 2,560,000 cases, nestest 8991 lines, sprite_hit_tests 11/11, ppu_vbl_nmi 4/10 — the shortfall is recorded in the evidence file itself, not hidden). All three canaries re-verified by conductor: nestest 8991/8991 byte-exact (the highest-risk one, since wiring NMI is CPU-visible), golden_frame_bg green, golden_frame_sprites green. RESULT: sprite_hit 11/11 pass; ppu_vbl_nmi 4/10 with 6 waived. The shortfall is architectural and was diagnosed against the real fetched ROMs, not guessed: cpu::exec::CountingBus samples nmi_line() once per whole bus op and NesBus ticks 3 PPU dots strictly after a register read completes, so nesdev's sub-CPU-cycle "read $2002 on the very clock the flag sets" race is unreachable; the one-clock-early case IS reachable and is implemented. Five of six failures share one signature (suppression boundary exactly one CPU cycle / 3 dots early), cross-checked against an independently reported matching symptom (forums.nesdev.org/viewtopic.php?t=17682) — one root cause, not six bugs. 10-even_odd_timing fails at a separate $2001-write-timing sub-test and was honestly NOT claimed to share that cause. CONDUCTOR MECHANICAL CHECK: build_report refuses a waiver naming a non-open ticket — verified by temporarily marking W1-05b done, which made local-gate.sh fail with "waiver for ppu_vbl_nmi/02-vbl_set_time names ticket W1-05b, which is not open". So the ticket could NOT be closed by waiving harder; per Brad's ruling the 6 waivers were repointed to a new W1-05c that owns the sub-cycle timing work, guarded by the 2,560,000-vector and 8991-line suites, with waiver expiry 2026-11-01 forcing it red if ignored. Two blockers the agent resolved beyond pre-flight: sprite_hit_tests' manifest protocol tag was wrong (that ROM generation predates blargg's $6000 runtime — uses a $00F8 RAM result byte, verified against the fetched readme.txt and source/runtime/validation.a), and sprite_overflow_tests almost certainly shares the same mistag, flagged in the manifest and TESTING.md for a future ticket rather than silently fixed.

2026-08-03 W1-06 done — frontend shell: winit+egui window (eframe 0.35.0, NO direct wgpu dep — confirmed exactly one `wgpu v29.0.4` in the whole lockfile via `cargo tree -d`/grep), CPU-blit rendering (`rf-renderer`'s new `palette`/`frame` modules resolve `PpuPixel::palette_index` to RGBA using a 64-entry NES 2C02 table sourced from TetaNES's `ntscpalette.pal`, this project's own cited proof-of-stack), pause/step-frame/step-scanline controls (`retroforge::stepper::EmuStepper`, windowless and unit-tested — 13 tests covering pause/resume transitions, step_frame advancing exactly one frame, step_scanline advancing exactly one scanline in the ordinary case, exactly 240 visible scanlines per steady-state frame boundary, and (advisor-caught, see below) a defensive per-step cycle budget), ROM open dialog (`rfd` 0.17.2, native picker + `rf_cart::Cartridge::load` console-agnostic validation before ever touching `rf-nes`), and FM-01 core-panic containment (`retroforge::core_thread`: real OS thread, `catch_unwind` + a custom panic hook that force-captures a backtrace regardless of `RUST_BACKTRACE` so the trace tail is deterministic in CI, structured `CoreCrashReport` sent over a channel, error dialog with message/location/trace-tail; injected-panic test written so it would fail if `catch_unwind` were removed — asserts the crash report actually arrives AND `handle.join().is_ok()`, not just that the process survived; re-ran that test in isolation with `--test-threads=1` to confirm it doesn't depend on another test having already installed the panic hook). API-drift traps hit and resolved by reading the pinned 0.35 source directly (not training data): `eframe::App::ui` now takes `&mut egui::Ui` (not `&Context`); `TopBottomPanel`/`SidePanel` no longer exist, replaced by unified `egui::Panel::top/bottom/left/right(id).show(ui, ...)`; `ui.close_menu()` renamed `ui.close()` — all three noted in `app.rs`'s module doc for the next agent. ADVISOR REVIEW CAUGHT TWO REAL BUGS BEFORE CLOSE (fixed, not just noted): (1) `step_scanline`/`step_frame`'s shared loop had NO iteration bound — it runs `Cpu::step` until a PPU boundary fires, which `rf-nes`'s public API never actually guarantees is reachable (a `JAM`/`KIL` opcode re-executes forever across repeated `Cpu::step` calls per that crate's own doc), and this loop runs *inside* the core thread's guarded closure, so an unbounded hang there would also block `CoreCommand::Shutdown` from ever being drained — worse than the failure FM-01 was written to contain. Fixed with a `CYCLE_BUDGET` (four NTSC frames' worth of master cycles) defensive cutoff on both loops, `tick_running` changed to report `false` (not a fresh frame) when the budget fires rather than the boundary, plus three new tests proving termination with a tiny test-only budget override (not just that the constant exists in source) — one of which caught its own test bug on first write (the initial budget chosen was large enough to accidentally satisfy the very first, short "boot artifact" frame boundary rather than proving anything, same trap as the earlier 240-scanline test; fixed by using a budget below even that boundary). (2) The crash dialog left `self.core` populated after `CoreEvent::Crashed`, so the Run/Step Frame/Step Scanline buttons stayed enabled and quietly sent into a channel nobody was reading anymore — fixed by clearing `self.core` the moment a crash is latched, which naturally disables the transport buttons until the user reopens a ROM (FM-01's own documented recovery path). workspace: 358 passing / 0 failed / 1 ignored (unchanged rf-state fixture-regenerator; was 330 at W1-05b close) — +28 net new (rf-renderer 1 -> 9, retroforge 0 -> 20; the crate's prior single `crate_is_wired` marker tests are the "1"/"0" baselines, not zero-vs-zero). CANARIES unperturbed: nes6502 2,560,000/2,560,000, nestest 8991/8991 byte-exact, `golden_frame_bg` green, `golden_frame_sprites` green. Full mechanical gate green: fmt/clippy(--all-targets, -D warnings)/test/arch/plan/traceability/evidence all exit 0. LICENCE FINDING, REPORTED NOT SILENTLY FIXED (per this ticket's own instruction): `cargo deny check licenses` FAILS with 21 rejections — `egui-winit`'s default features (`clipboard`→arboard→clipboard-win/error-code, Windows-only, BSL-1.0, 2 crates; `links`→webbrowser→url→idna→the icu_*/zerovec/yoke/litemap/writeable/tinystr/potential_utf family, Unicode-3.0, 18 crates) plus egui's bundled `epaint_default_fonts` (1 entry, `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0`) pull three permissive-but-not-yet-allowlisted licence families past NFR-011's `deny.toml`. All three are OSI-approved/non-copyleft (no GPL-family violation), full detail in `docs/TECH_STACK.md`'s UI row — needs a policy call (widen the allowlist vs. trim eframe/egui-winit default-features and lose clipboard/hyperlink/bundled-fonts) that's outside this ticket's write scope (`deny.toml` not in `crates/retroforge/**`/`crates/rf-renderer/**`). MANUAL CHECKLIST (this sandboxed macOS agent has no screen-recording/assistive-access permission, so visual confirmation was not possible — reporting exactly what was and wasn't checked): built and ran `./target/debug/retroforge` in the background; it registered as a real GUI process (`System Events` resolved its unix pid to process name "retroforge", which only happens for an app that opened a genuine window/event-loop context) and produced zero stderr/stdout output (no panic, no wgpu/winit init error) for the several seconds it ran before being killed cleanly. Could NOT visually confirm the window paints/live-frame-blits, the Open ROM dialog's native picker, or the button interactions — those three sub-criteria of "manual checklist" are BLOCKED-WITH-EVIDENCE (env has no display-capture/accessibility grant), not silently assumed passing.

2026-08-03 W1-06 conductor verification — full seven-command gate re-run INDEPENDENTLY (RF-L-08): fmt 0 · clippy 0 · cargo test --workspace 0 (358 passed / 0 failed / 1 ignored; retroforge 0->20, rf-renderer 1->9) · validate-arch 0 · validate-plan 0 · validate-traceability 0 · validate-evidence 0 · cargo deny check licenses "licenses ok". All four canaries re-verified: nes6502 2,560,000/2,560,000, nestest 8991/8991 byte-exact, golden_frame_bg green, golden_frame_sprites green. ONE-WGPU PROOF: Cargo.lock contains exactly one wgpu, no direct wgpu/egui entries — the two-versions trap found in pre-flight was avoided. PRE-FLIGHT FOUND TECH_STACK WAS IMPOSSIBLE: it pinned wgpu 30.0 AND egui/eframe 0.35.0 while mandating lockstep, but egui-wgpu 0.35.0 depends on wgpu 29.0.4 and 0.35.0 is the newest egui published — corrected at the source, and W1-06 takes no direct wgpu dep at all (its own acceptance allows a CPU blit pre-W3). MUTATION-TESTED the two mechanically-testable criteria, since a GUI ticket is the easiest place to ship untested code: removing step_frame's forced pause failed the right stepper test; making the FM-01 handler contain a panic but never send CoreEvent::Crashed failed injected_panic_on_core_thread_is_caught_and_reported_with_trace_tail — i.e. the test asserts the crash is REPORTED, not merely survived. LICENCE RULING (Brad): 21 rejections (BSL-1.0 via arboard, Unicode-3.0 via webbrowser->url->idna, OFL-1.1/Ubuntu-font-1.0 for bundled fonts — all permissive, no copyleft, no NC/ND) resolved with 21 documented per-crate exceptions in deny.toml, the mechanism NFR-011 prescribes. A feature-trim was tried first and proved unachievable: eframe hard-enables egui-winit's "clipboard" and "links" regardless of its own default-features, verified by scratch-crate resolution. MANUAL CHECKLIST NOT COMPLETED, stated as a gap rather than a pass: the window painting, the native ROM picker and transport-button response could NOT be verified in this sandboxed macOS environment (no screen-recording/assistive-access grant). The binary does run as a real GUI process with no panic and no winit/wgpu init error, but a human with a desktop session must confirm the visual criteria.

2026-08-05 W1-07 implementation — `rf-input` (host-agnostic `Key`/`NesButton`/`KeyMap`/`InputLatch`, 28 tests) plus `.rfreplay` (single UTF-8 text format, `ReplayLog`/`ReplayRecorder`/`ReplayPlayer`, byte-exact round trip, refuses CRLF/non-ASCII/bad-magic/bad-version/unrecognized-header-key/malformed-input/port-mismatch/wrong-ROM-hash with diagnostics, never panics — unrecognized `[Header]` key is a deliberate hard-refuse, opposite of `.rfstate`'s chunk-level skip-unknown, documented in SAVE_STATES.md §3). Live wiring in `retroforge`: `src/input_map.rs` (`egui::Key -> rf_input::Key`, the only other egui-touching module besides `app.rs`), one `AtomicU64`-packed `SharedInputFrame` (no mutex in the frame loop), `EmuStepper::latch_and_advance_frame` as the ONE shared latch-then-advance path both live gameplay and the determinism/replay suite go through. Determinism suite (`crates/retroforge/tests/determinism.rs`, 8 tests): a hand-assembled NROM fixture that actually strobes/reads $4016 into a sticky WRAM checksum (the all-zero `synthetic_nrom` used elsewhere never reads $4016 — would have made criterion 3 pass vacuously, per pre-flight). PIPELINE-DELAY FINDING: input latched before a frame lands in WRAM by the end of that same frame (zero extra delay) — verified empirically, not assumed. SECOND FINDING (verify-before-shipping in action, advisor-caught overclaim fixed): the fixture's own poll loop periodically misses one frame's vblank (period 12, starting frame 8) — MEASURED FACT: deterministic, input-independent (single-frame pulses at every index 0-39, one fresh run each). The mechanism (nesdev's one-dot-early `$2002`-read vblank suppression, `crates/rf-nes/src/ppu`'s `suppress_vblank_this_frame`, verified in W1-05b) is offered as the most likely explanation, NOT independently confirmed — confirming it would need instrumenting `rf-nes` internals, outside this ticket's write scope; the test doc now says so explicitly rather than stating it as fact. The anti-vacuity test was redesigned around the measured pattern (persistent multi-frame divergence + empirical first-divergence detection, bounded to land within the measured ~12-frame period, not a single substituted frame) after the naive version failed and was root-caused rather than papered over. MUTATIONS: (1) removing the `set_controller_buttons` call from `latch_input` failed `different_logs_produce_different_and_sticky_hash_sequences` (and also `positive_known_button_byte_lands_at_expected_wram_address`) as required; (2) swapping two `KeyMap::default_nes` entries (Z<->X) failed `positive_known_button_byte_lands_at_expected_wram_address` (which now goes through the real `Key`->`KeyMap`->`InputLatch` pipeline, not a hand-rolled bit literal, so this mutation is actually exercised end-to-end) and three `rf-input` unit tests. Both restored, `git diff` clean. KNOWN GAP, not fixed: `CoreCommand::StepFrame`/`StepScanline` (debugger single-step) do NOT latch live input — only the continuous Running path does, via `tick_running_with_input`; a defensible reading of "reads them once per frame" but an asymmetry worth a conductor's eyes. workspace: 405 passing / 0 failed / 1 ignored (was 358 at W1-06 close), verified both with `roms/` present and with it temporarily moved aside. (The implementing agent's own report said "0 ignored"; the conductor's independent count is 1 — the same long-standing rf-state fixture-regenerator that has been ignored since W1-05b.) Full seven-command gate green: fmt 0 · clippy(--all-targets, -D warnings) 0 · test 0 · validate-arch 0 · validate-plan 0 · validate-traceability 0 · validate-evidence 0. Not committed / not closed — conductor owns status mutation and independent gate re-run (RF-L-08).

2026-08-05 W1-07 done — keyboard input + InputFrame latch + `.rfreplay` log. Conductor verification: full seven-command gate re-run INDEPENDENTLY (RF-L-08): fmt 0 · clippy(--all-targets, -D warnings) 0 · cargo test --workspace 0 (**406 passed / 0 failed / 1 ignored**, was 358 at W1-06 close; identical count with `roms/` present and with it moved aside) · validate-arch 0 · validate-plan 0 · validate-traceability 0 · validate-evidence 0. TWO CHECKS OUTSIDE THE SEVEN, run because this ticket touched `Cargo.lock` and two manifests: `cargo deny check licenses` → "licenses ok", and `grep -c '^name = "wgpu"$' Cargo.lock` == 1 (retroforge's manifest is where the two-wgpu trap lives). MUTATIONS re-run independently, not taken on report: neutering `EmuStepper::latch_input` failed `different_logs_produce_different_and_sticky_hash_sequences` + the positive WRAM test; swapping `KeyMap::default_nes`'s Z/X failed the positive WRAM test (which bites only because it drives the real `Key`→`KeyMap`→`InputLatch` pipeline rather than a bit literal). Both restored and verified byte-identical **by checksum**, not by eye. PRE-FLIGHT VALUE: criterion 3 would have passed vacuously — the all-zero synthetic NROM used elsewhere runs `BRK` forever and never reads `$4016`, so "same log ⇒ same hashes" is byte-identically true with the input wiring absent entirely; the ticket was re-specified around a hand-assembled `$4016`-reading fixture plus a mandatory anti-vacuity half (different logs ⇒ different hashes). CONDUCTOR FIX (tempdir() precedent — in scope, small, verified): `CoreCommand::StepFrame` did not latch input while `stepper.rs`'s module doc claimed `latch_and_advance_frame` was the only path any input-driven caller takes — a doc-vs-code contradiction this ticket introduced. Now latches then force-pauses (FR-DBG-004); `StepScanline` deliberately still does not, because it stops mid-frame and latching there would break ARCHITECTURE §6's frame-boundary rule — the asymmetry is commented in place. Pinned by a new test that fails under the latch mutation. FINDING recorded at its actual confidence: the fixture's poll loop deterministically misses one frame's vblank on a ~12-frame period (measured, input-independent); the nesdev `$2002`-suppression mechanism is the likely explanation but is NOT confirmed, and is deliberately not cross-referenced to W1-05c, which owns the *unreachable* sub-cycle case. STILL UNVERIFIED, inherited from W1-06 and not quietly dropped: the LIVE keyboard path in a real window. Every headless half is proven — key table, latch, AtomicU64 hand-off, and an `InputFrame` reaching WRAM through a real `$4016` read — but that egui delivers `key_down` in an actual window needs a human with a desktop session, same sandbox limitation (no screen-recording/assistive-access grant) that left W1-06's window/dialog/transport criteria open.

2026-08-05 W1-05c BLOCKED at 9/10 (not done — honest status, see below) — sub-cycle VBL/NMI suppression timing. `ppu_vbl_nmi` 4/10 → **9/10**: 02-vbl_set_time, 05-nmi_timing, 06-suppression, 07-nmi_on_timing, 08-nmi_off_timing all now pass; only 10-even_odd_timing remains. THE LEADING HYPOTHESIS WAS REFUTED, NOT ADOPTED: the pre-flight ranked "register access sequenced before the cycle's 3 dots" as most likely, and the `02-vbl_set_time`-alone discriminator showed a uniform `CpuBus::read` ordering swap is **self-cancelling** on that ROM — its own `sync_vbl` convergence reads shift by exactly as much as the deliberate test read. Changing all six ROMs at once would have hidden that. TWO SEPARABLE MECHANISMS were actually needed, and the conductor's mutation testing proves they are separable rather than one change described two ways: (1) `Ppu::read_status` now answers more rows of nesdev's "VBL Flag Timing" table — the same-clock (241,1) case plus its (261,1) clear-side mirror; reverting this arm alone breaks 02/03/05/06/07/08. (2) `NesBus::nmi_level_latch`, a one-PPU-**dot**-delayed NMI-level snapshot, because `CountingBus` samples after the whole bus op and a VBlank set can land in a cycle that is not a `$2002` access at all, so `read_status` never gets to intervene; reverting this alone breaks only 05/06/07/08. A whole-cycle-wide latch was tried first and measured exactly 2 rows too wide. THE (261,1) ARM IS NOT FROM THE WIKI (which describes no read-vs-clear race) and says so: it is justified against `03-vbl_clear_time`'s own table per MASTER_PROMPT's "the test ROM wins", after fixing only the set side passed 02 and **broke a previously-passing 03**. GUARDRAIL PREDICTION HELD: the pre-flight argued nestest and the vector suite are structurally immune because `trace.rs`'s `ppu_columns()` derives the PPU columns arithmetically from `master_cycle` and the vector suite runs on a PPU-free mock — both unchanged, and `master_cycle` still advances exactly once per bus op (only the dot loop was split). NO EXPECTATION WAS WEAKENED: `blargg_roms`' `must_pass` flags went false→true for five ROMs (tightening the suite), and `ppu/tests/nmi.rs` is purely additive — verified by the conductor, since re-baselining a red PPU suite was this ticket's single largest risk. Conductor gate re-run INDEPENDENTLY (RF-L-08): fmt 0 · clippy 0 · test 0 (**409 passed / 0 failed / 1 ignored**, was 405) · arch 0 · plan 0 · traceability 0 · evidence 0 (after regeneration). Canaries: nes6502 2,560,000/2,560,000 · nestest 8991/8991 byte-exact · golden_frame_bg green · golden_frame_sprites green · sprite_hit_tests 11/11 · the 4 previously-passing ppu_vbl_nmi ROMs still pass. BLOCKED, NOT DONE: acceptance criterion 1 requires 10/10 and the deletion of every waiver naming this ticket, so `done` would be a false claim. W1-05b's "one shared root cause across all six" hypothesis is now PARTLY REFUTED and `waivers.toml`'s header was corrected rather than left to rot — it held for the five read-side ROMs, not for 10-even_odd_timing, which needs a `$2001` write to land EARLIER while every mechanism here moves effects LATER. Five waivers DELETED (not re-dated); the one remaining is rewritten with the refuting evidence and a "do not retry by globally re-sequencing register access — measured not to work" note. THIS BLOCKS NOTHING IMMEDIATELY: ROADMAP's Phase 1 exit criteria do not mention `ppu_vbl_nmi`; "all pass headless" is a **Phase 2** exit criterion, so the real deadline is Phase 2's exit or the 2026-11-01 waiver expiry. A scope-split decision (amend criterion 1 to the five read-side ROMs and open a successor) is recorded in the ticket notes for Brad — deliberately not taken unilaterally, since amending acceptance to match what was achieved is goalpost-moving.

---

## PHASE 1 EXIT GATE — 2026-08-05 — **NOT PASSED** (criteria → evidence)

Run per PLAYBOOK's wave-gate loop (D-002), iteration 1 of a cap of 3. Conductor did inventory + verify; a **challenger** agent that implemented none of Phase 1 (maker ≠ verifier) independently re-derived the criteria from ROADMAP/TESTING and attacked the evidence. The challenger reproduced all five conductor-found gaps without being shown them, and added four more. This is the first Phase 1 gate section ever recorded — PLAYBOOK requires one at every phase gate, and the challenger's finding #2 is that none existed; every entry since the 2026-07-15 Phase 0→1 design gate has been a per-ticket close note.

**Inventory:** 11 tickets (W1-01a/b, W1-02, W1-03, W1-04a/b, W1-05a/b/c, W1-06, W1-07) — 10 `done`, W1-05c `blocked` at 9/10. 10 distinct FR/NFR: FR-CORE-002/003/020/021/022/023, FR-DBG-003/004, FR-FE-003, FR-STATE-006. Stories E1-S1, E1-S2, E1-S4, E5-S1.

**THE TWO SOURCE DOCS DISAGREE ABOUT WHAT PHASE 1 REQUIRES** — reported, not silently resolved by picking the convenient one. ROADMAP lists 4 bullets; TESTING §8's Phase-1 row lists 5 items, adding `instr_test-v5 pass` and `roundtrip ... green`. ROADMAP places `instr_test-v5` under **Phase 2**. Both readings fail, so the verdict is unchanged either way — but a project with two authoritative docs specifying different gates can "pass" against whichever is convenient, which is the actual defect.

| # | Criterion | Verdict | Evidence |
|---|---|---|---|
| 1 | nes6502 vectors 100% (official + illegal) | **MET** | re-ran independently: `cargo test -p rf-nes vectors -- --nocapture` → 151 opcodes/1,510,000 cases + 105 opcodes/1,050,000 cases, 0 failed — exit 0 |
| 2 | nestest byte-exact | **MET** | re-ran independently: `cargo test -p rf-nes -- --nocapture nestest` → 8991 compared, 8991 matched, 0 mismatched — exit 0 |
| 3 | Two NROM homebrew titles boot (Alter Ego + neslib fixture) | **CONTRADICTED** | Nothing loads or boots either title — `grep -rn "alter_ego\|neslib" crates/` → 0 hits outside comments. `roms/nes/alter-ego/alter_ego.zip` is fetched but never unzipped or executed. Owned by **W2-10 + W2-11, both Phase 2, both `todo`** |
| 4 | Frame stepping works | **UNVERIFIABLE** | Headless step-frame/step-scanline tests pass (within the 409). Visual confirmation in a real window remains undone — same sandbox limit (no screen-recording/assistive-access grant) recorded for W1-06 and W1-07; the challenger has it too and did not re-confirm |
| 5 | Determinism: 2× **10k**-frame runs, identical per-frame **state** hashes | **CONTRADICTED, two axes** | (a) SCALE: the only double-run test uses `build_script(24, None)` — 24 frames, >400× short; no 10k-frame test exists. (b) COVERAGE: the hash excludes PPU internals and APU by design (rf-nes implements no `EmulatorCore::save_state`), so it **cannot see a PPU/APU divergence at any frame count** — raising the count alone does not close this. Full state is owed by **W2-04** (Phase 2, `todo`) |
| 6 | TESTING §8 only: `instr_test-v5` pass | **CONTRADICTED** | ROM fetched to `roms/nes/instr_test-v5/all_instrs.nes`; executed by nothing. Its only `.rs` appearances are JSON-shape unit tests using the string as a literal. Absent from `local_gate_evidence.rs` (4 suites) and from `local-gate.json`. TESTING §4 tags it Tier **A ("every PR")** — that label is also false; **no ticket owns it** |
| 7 | TESTING §8 only: roundtrip suite green | **CONTRADICTED** | No NES state-roundtrip suite exists; FR-STATE-002 is owned entirely by **W2-04** (`todo`). W0-05's roundtrip tests cover the generic TLV container with synthetic payloads, not NES machine state |
| 8 | Full seven-command gate | **MET** | re-ran independently by both conductor and challenger: fmt 0 · clippy 0 · test 0 (**409 passed / 0 failed / 1 ignored**) · arch 0 · plan 0 · traceability 0 (101/101, zero dangling) · evidence 0 (nes6502 2,560,000/2,560,000 · nestest 8991/8991 · sprite_hit 11/11 · ppu_vbl_nmi 9/10) |
| 9 | Does W1-05c (blocked, 9/10) block Phase 1? | **No** | Re-derived independently from ROADMAP by the challenger: Phase 1's bullets never mention `ppu_vbl_nmi`; it appears only under **Phase 2**'s exit criteria. TESTING §8's Phase-1 row omits it too. Holds under both readings |

**Mechanisms attacked, not just read.** The challenger checked out `4b97cf1` (code landed, evidence not yet regenerated) into a disposable worktree and confirmed `validate-evidence.mjs` genuinely fails there with 3 STALE errors — the staleness gate works, rather than merely being claimed to. It also found that **a skipped ROM suite is indistinguishable from a passing one in default `cargo test` output** (`RF_NES6502_VECTORS=/nonexistent` still prints `test ... ok`; the SKIP diagnostic needs `--nocapture`). That is mitigated by design — the evidence file is the real gate for those suites, per TESTING §4 — but it means the workspace pass count, read alone, proves nothing about whether ROM-backed suites ran.

**Finding with the longest reach: R-05's phase gate is not enforced anywhere in code.** RISKS.md R-05 names its mitigation verbatim as "plan.json phase gates — no Phase-N ticket starts before N-1 exit criteria pass", and PLAYBOOK states the same rule. But `validate-plan.mjs`'s claimable computation is purely `depends_on`-derived plus a manual `hold` flag. Live proof from this very session: it lists W2-01a, W2-02, W2-06…W2-11, **W3-01 (Phase 3), and W4-01/02/06a/07/08 (Phase 4)** as "claimable now" while Phase 1 has not exited. The control is honour-system only, which is precisely how a phase gate gets skipped without anyone deciding to skip it.

**Also found:** only 4 of ~24 fetched NES test-ROM suites are executed by any code path (nes6502, nestest, sprite_hit_tests, ppu_vbl_nmi) — most of the rest are legitimately Phase 2+ scope, but `instr_test-v5` carries a Phase 1 claim. And DESIGN_REVIEW's G-34 records this exact ROADMAP/TESTING drift as already "fixed" — that was a wording alignment only; the implementation gap was never closed, so the conflict has looked resolved on paper since July while staying open in fact.

**BOTTOM LINE: Phase 1 does not exit.** Two of four ROADMAP criteria are solidly met on independent re-run; two are contradicted, and both contradicted ones depend on Phase 2 tickets (W2-04, W2-10, W2-11) that have not been started. **No amount of Phase 1 work can close them** — this needs a board decision from Brad, recorded as HANDOFF notes on W1-07, W2-04, W2-10 and W2-11. Per the wave-gate cap, this is iteration 1; the gap set is now recorded, so iteration 2 should only re-check flagged rows, never re-run the phase.

2026-08-05 PHASE 1 GATE — ITERATION 2, board+doc correction pass (Brad approved "do recommended"). Acting on iteration 1's verdict, which found two Phase 1 exit criteria unsatisfiable by any Phase 1 work: satisfying them as written required **31 of Phase 2's 71 points first** (W2-01a→W2-01b→W2-04 for save-state, plus W2-10+W2-11 for the fixtures), inverting the phase order the gate exists to enforce (R-05). **ROADMAP amended** (now explicitly AUTHORITATIVE for phase exits): Phase 1 keeps nes6502 100%, nestest byte-exact, frame stepping, and 2×10k-frame determinism over **reachable** state; "two NROM homebrew titles boot" and full-machine-state determinism moved DOWN to Phase 2. That loses no coverage — Phase 2 already required both in stronger form ("RF-Scroller plays start-to-finish and Alter Ego plays by hand"; "save-state roundtrip + replay determinism green"). The 10k-frame *scale* was kept, since that is the half that catches drift a short run hides; only the *state scope* is staged, because a hash cannot cover PPU/APU before the core can serialize them. **TESTING §8 no longer restates the criteria** — it now declares ROADMAP authoritative and summarizes, which removes the duplication that let the two drift (DESIGN_REVIEW G-34 "fixed" that drift in wording only, in July, and it reopened). **TESTING §4 now marks `instr_test-v5`, `cpu_timing_test6`, `instr_timing`, `branch_timing_tests` and `cpu_interrupts_v2` as "NOT WIRED (W2-12)"** — they were labelled Tier A ("every PR") while executed by nothing; a tier label that overstates coverage is worse than an honest gap. THREE TICKETS CREATED: **W1-08** (10k-frame double-run, 3pts, Phase 1 — closes the scale half only; the coverage half is explicitly fenced to W2-04), **W1-05d** (odd-frame `$2001` write timing, 3pts, Phase 1 — inherits W1-05c's remaining waiver and its "do not retry by globally re-sequencing register access, measured not to work" warning), **W2-12** (wire the unexecuted Tier-A CPU suites, 5pts, Phase 2). **W1-05c CLOSED done** under Brad's option-B scope split: its criterion 1 is amended to the five read-side ROMs, which is exactly what the evidence supports — the ticket bundled two defects that the work itself proved independent, so leaving it "not done" would have mis-described a spec error as a delivery failure. The `[a-c]` ticket-id suffix class was widened to `[a-z]` in BOTH `crates/rf-harness/src/accuracy.rs` and `scripts/validate-plan.mjs` (two independent copies of the same pattern — the second was found only by running the validator) so `W1-05d` validates; `ticket_id_pattern_accepts_documented_shapes` was updated WITH a doc comment stating why the expectation changed and keeping every case the pattern actually protects against. Board: 67→**70 tickets, 379→390 pts**, 18 done. Gate: fmt 0 · clippy 0 · test 0 (409 passed / 0 failed / 1 ignored) · arch 0 · plan 0 · traceability 0 · evidence 0 · `cargo deny check licenses` "licenses ok". **Phase 1 still does NOT exit** — W1-08 and the frame-stepping visual check remain; the difference is that both are now closable within Phase 1, which was the point of the correction.

2026-08-06 W1-08 done — determinism at scale: 10k-frame double-run. Closes the SCALE half of ROADMAP's amended Phase 1 exit criterion ("2× 10k-frame runs, identical per-frame hashes over reachable state"); W1-07 built the mechanism but ran 24 frames, over 400× short. MEASURED, NOT GUESSED (conductor pre-flight, by temporarily raising the existing test's frame count, timing, restoring, and verifying byte-identical by checksum): debug ~4.7ms/frame ⇒ 2×10k ≈ 93s, which would nearly triple the ~45s `cargo test --workspace`; release is 10.5× faster ⇒ ~9s. So both new tests are `#[ignore]`d and invoked in **release** from a dedicated CI step and from `scripts/local-gate.sh`. That measurement also forced amending an acceptance clause written the day before, which had assumed a debug framing and mandated an evidence row — corrected in the claim commit rather than discovered mid-ticket. EVIDENCE-ROW DECISION: **against**, deliberately, with the reasoning written into `docs/TESTING.md` §6 rather than only into a ticket note. The evidence mechanism exists for suites CI **cannot run at all** (gitignored fetched ROM corpora, where a skip is indistinguishable from a pass); this fixture is a synthetic in-code NROM — nothing to fetch, nothing to skip, nothing to fake — and at ~9s it runs directly, in full, in CI on every PR, which is a *strictly stronger* guarantee than a staleness-triggered row that only re-fires when `coveredPaths` changes. Adding one would have cost `rf-harness` a dependency on the `retroforge` lib (pulling eframe/wgpu into the harness build) for no coverage gain. THE MOST VALUABLE RESULT IS A WEAKNESS THE IMPLEMENTING AGENT FOUND AND REPORTED UNPROMPTED: it ran a third, unrequested mutation — replacing `state_hash()` with a constant — and found that criterion 1's test **passes vacuously on its own** (two runs of a constant are trivially identical). The conductor reproduced this exactly: the divergence test FAILS under that mutation while the identical-runs test PASSES. So criterion 1 derives its force only from being paired with the divergence test over the same `run_script`/`state_hash` path, and that coupling is now documented permanently in the test's own doc comment so a future edit cannot silently gut it. Conductor gate re-run INDEPENDENTLY (RF-L-08): fmt 0 · clippy 0 · test 0 (**409 passed / 0 failed / 3 ignored**; wall 41.4s vs ~45s before — no regression, the whole point of the `#[ignore]`) · arch 0 · plan 0 · traceability 0 · evidence 0; the two 10k tests re-run in release at 9.34s, matching the pre-flight extrapolation. TWO CONDUCTOR RULINGS: (1) the two "scope widenings" the agent flagged were the conductor's own defect — acceptance criterion 2 names `.github/workflows/ci.yml` and `scripts/local-gate.sh` explicitly while `write_scope` listed neither, a self-blocking write_scope (the board's most common defect, six instances now); fixed by adding the two EXACT paths, never a glob. The agent handled it correctly: flagged both, appended a HANDOFF note before editing, touched nothing else. (2) the determinism check was moved to run **before** local-gate.sh's four ROM-directory pre-checks — because both tests are `#[ignore]`d, that script is the only local path that runs them, and the suite needs no ROMs at all, so ordering it behind the ROM checks meant a contributor without a fetched `roms/` could never run it; ~9s spent before a missing-ROM run reports its missing directory is the cheaper mistake. **PHASE 1 IS NOW ONE HUMAN CHECK FROM EXIT**: nes6502 100%, nestest byte-exact, and 10k determinism are all met and independently verified; only "frame stepping works" remains, and it needs a desktop session this sandbox cannot provide.

2026-08-06 W2-13 done — open a zipped ROM (requested directly by Brad, out of phase order, recorded plainly rather than renumbered: the phase gate stops scope drift in unattended builds, it does not veto the product owner). Opening a `.zip` now resolves the ROM inside it. PLACEMENT RULING — this lives in `crates/retroforge` ONLY, **not** `rf-cart`, after the conductor was talked out of the wrong answer: the tempting case was that `rf-cart` owns cartridge identity and RA convention hashes the ROM *inside* an archive, with W2-11 (Alter Ego ships as `alter_ego.zip`) and W2-07 as future consumers. Two things kill it — `rf-nes` depends on `rf-cart`, so an unconditional zip dep drags flate2/zlib-rs and **zopfli, a compressor**, into the NES core, and the default-off-feature mitigation is itself the tell that the placement fights the architecture; and this project already recorded the same reasoning in `crate::system`'s "Mapper scope" note, deferring an abstraction until a second consumer exists to inform its shape. W2-11 can unzip in the fetch script; promoting a tested 40-line function later is cheap, unwinding a core-crate charter expansion is not. PRE-FLIGHT compile-probed `zip 8.6.0` in a scratch crate rather than reading docs, and **pre-cleared licences** — all 16 transitive crates are MIT/Apache-2.0/Zlib/Unlicense/0BSD, every one already on `deny.toml`'s allowlist, so **no new per-crate exception was needed** (W1-06 lost a round-trip to exactly this class of surprise); `cargo deny check licenses` re-run in the real tree after `Cargo.lock` moved → "licenses ok". DESIGN: entries are identified by **sniffing bytes through `rf_cart::Cartridge::load`, never by extension** — the happy-path test names its entry `some_game_v1.0 (PD).bin` so an extension-matching implementation fails it; a zip with no ROM, or with two, is refused with a diagnostic naming what was found, never a silent pick, since zip entry order is an artifact of how the archive was written. UNTRUSTED-INPUT POSTURE matches `rf-state`'s zstd precedent: caps bound bytes **actually read** (`Read::take`), never the central directory's attacker-controlled `size()`, plus a cumulative cap because a per-entry cap bounds nothing across thousands of entries; nested archives are skipped rather than recursed; nothing is ever written to disk — which is *why* path traversal is a non-issue, stated in the module doc so a future edit adding real extraction must re-open the question. `zip` was added to the **first** dialog filter alongside `nes`, not a separate one, since that is the default selection — a loader that can read archives the picker cannot select is a feature nobody reaches. MUTATION: making the zip branch return the raw archive bytes failed 7 of 8 new tests including the anti-vacuity `zip_with_no_rom_is_refused`; restored byte-identical. Implemented by the conductor directly rather than delegated (3 files, ~40 lines — briefing costs more than doing; departure from the standing subagent instruction recorded, not silently taken). Gate: fmt 0 · clippy 0 · test 0 (**417 passed / 0 failed / 3 ignored**, was 409) · arch 0 · plan 0 · traceability 0 · evidence 0 · licences ok. UNVERIFIED, not claimed: the native picker actually showing/accepting a `.zip` needs a desktop session — fold into the same manual pass as Phase 1's outstanding frame-stepping check.

2026-08-06 W2-14 done — FIX: a stepped frame never reached the UI. Reported by Brad from the first real desktop session ("run works and can play game, the step frame and scanline seem to pause and do nothing"). Diagnosed before touching code, per the bug-fix discipline. **ROOT CAUSE 1 (primary):** `core_thread.rs` sent `CoreEvent::Frame` from exactly one place — inside `if stepper.tick_running_with_input(...)`, which returns false whenever Paused. So Step Frame/Step Scanline advanced the machine, rendered into the sink, force-paused, and then **silently discarded the frame**. The emulator really was stepping; the user simply never saw it. **ROOT CAUSE 2 (compounding):** `app.rs`'s `pump_core_events` only requested a repaint while `self.running`, so even once the frame was sent it would arrive milliseconds *after* the click's own repaint completed and sit unconsumed until an unrelated event woke the UI — fixing only root cause 1 would have produced an intermittent "works if you jiggle the mouse" bug. Both fixed together: a `stepped` flag on the core thread, and an `awaiting_stepped_frame` flag that keeps the UI repainting until the frame lands. **NOT A BUG, recorded so it isn't "fixed" later:** `FrameBuffer` has no clear step, so a scanline step paints the new line over the previous frame — correct debugger behaviour, and why a single scanline step is nearly imperceptible by design. **WHY IT SHIPPED, worth more than the fix:** `EmuStepper`'s state machine had 13 tests and the FM-01 panic path was covered, but *nothing tested the seam between them* — that a `CoreCommand` produces a `CoreEvent::Frame`. W1-06's own notes predicted this exactly, warning "do not let it is a GUI ticket become a reason for zero tests", then tested the state machine and the panic path while leaving the command→frame wiring to a manual pass that could not run in a sandbox; the W1-07 conductor fix touched this very arm and its mutation proved the *latch* worked, not that a frame was *delivered*. Lesson recorded: when a manual checklist is known to be unrunnable, the mechanically-testable seam beside it deserves MORE coverage, not the same amount. Three new tests close it, including the negative case. MUTATION-TESTED BOTH DIRECTIONS: reverting to `if ran` reproduces the reported bug (both seam tests time out); widening to `if true` fails the paused-core test, proving the fix doesn't over-correct into busy-spinning. Gate: all seven exit 0, **420 passed / 0 failed / 3 ignored** (was 417). **FIELD VERIFICATION (Brad, same session)** — the evidence W1-06's checklist has awaited since 2026-08-03: window opens, paints live frames, ROM loads, game is PLAYABLE, keyboard input drives it; and separately, a "mapper 2 is not implemented" message reaching the status line confirmed the native picker, `rf-cart` parsing, and FR-CORE-013's diagnostic path all work end to end. W1-06 criteria 1 and 3 and W1-07's live-input path are DISCHARGED. Outstanding: one look to confirm stepping is now visibly working, since this fix landed after the report.

2026-08-06 W2-15 done — transport position readout (`frame N · scanline M` in the status bar). Raised by Brad immediately after W2-14: "what does step scanline do? because i dont see that with the rom" — a fair question with a real answer. Step Scanline advances 1/240th of a frame, `rf_renderer::FrameBuffer` deliberately has no clear step so the new line paints over the previous frame, and nothing in the UI reported position. The instrument was correct; its display had never been built, which made a working control indistinguishable from a dead one. PRE-FLIGHT TOOK THE CHEAP PATH, and it mattered: the obvious implementation exposes the PPU's scanline, but `rf-nes` has no public accessor, and `crates/rf-nes/src/{ppu,system}` sit in `validate-evidence.mjs`'s `coveredPaths` — so a 2-point status-bar ticket would have invalidated `docs/evidence/local-gate.json` and forced a full `local-gate.sh` regeneration (2.56M vectors + 8991 trace lines + 21 ROMs + the 10k determinism run) merely to go green. Instead `rf_core_api::CoreSink::video_scanline` **already carries `y`**, and `stepper.rs` already wrapped the sink to count scanlines — widening that wrapper gave the readout with **zero `rf-nes` change and zero evidence churn**, confirmed by `validate-evidence` still reporting the unchanged `retroforge_commit=9af46c2`. Position rides on `FrameMsg` itself rather than a new event, since W2-14 made every advance path send exactly one frame. DOCUMENTED LIMITATION, not papered over: `video_scanline` fires only for the 240 visible lines, so the readout does not tick through vblank (240-260) — which matches what `step_scanline` actually does, since it runs until a *visible* line completes and therefore advances through the rest of vblank into line 0 on a single press. That quirk is `step_scanline`'s and predates this ticket. MUTATION: dropping the position propagation from `run_until_next_frame` — tracking only the single-step path — fails `running_keeps_the_reported_scanline_updating`; that is the regression worth guarding, because a readout frozen during Run would survive a casual eyeball test while single-stepping still looked right. A TEST WAS NAIVE, NOT THE CODE: the first draft asserted after one `tick_running` and failed, because a fresh `EmuStepper` starts mid pre-render and its first `frame_count` tick is the documented boot artifact with zero visible lines drawn — the same trap this module's 240-scanline test and W1-06's cycle-budget test already record. Reasoning kept in the test's doc comment so nobody "fixes" the readout to invent a 0. Gate: all seven exit 0, **423 passed / 0 failed / 3 ignored** (was 420).

---

## PHASE 1 EXIT GATE — 2026-08-06 — **PASSED** (criteria → evidence)

Iteration 3 of the wave-gate loop (cap 3, not exceeded). Iteration 1 (2026-08-05) returned **NOT PASSED** with two criteria contradicted; iteration 2 corrected the criteria after establishing they demanded 31 of Phase 2's 71 points first; this iteration closes the remainder. Every criterion below was re-run independently by the conductor, or field-verified by Brad on real hardware — nothing is accepted on report.

| # | Criterion (ROADMAP, authoritative) | Verdict | Evidence |
|---|---|---|---|
| 1 | SingleStepTests `nes6502` 100% (official + illegal) | **MET** | `docs/evidence/local-gate.json`, regenerated on a clean tree: 2,560,000 / 2,560,000 cases, 0 fail, 256 opcodes. Challenger re-ran independently 2026-08-05: 151 opcodes/1,510,000 + 105 opcodes/1,050,000, exit 0 |
| 2 | nestest golden log byte-exact | **MET** | 8991 / 8991 lines matched, `first_divergence: null`. Challenger re-ran independently, exit 0 |
| 3 | Frame stepping works | **MET — field-verified** | Brad, real desktop session 2026-08-06: window paints live frames, ROM loads, game playable, keyboard drives it; "step frame clicks 1 frame ahead each time". Step Scanline verified correct and now observable via W2-15's readout. Two defects were found and fixed by this verification, not papered over: **W2-14** (stepped frames were rendered then discarded — the only send site was unreachable while paused) and **W2-15** (no position readout, so a correct scanline step was indistinguishable from a dead button) |
| 4 | Determinism: 2× 10k-frame runs, identical per-frame hashes over **reachable** state | **MET** | **W1-08**: two `#[ignore]`d release-mode tests, 9.34 s measured, run by a dedicated CI step and by `scripts/local-gate.sh`. Per-frame comparison with first-divergence detection, not final-hash-only — mutation-proven in both directions |

**Full gate at close:** fmt 0 · clippy 0 · `cargo test --workspace` 0 (**423 passed / 0 failed / 3 ignored**) · validate-arch 0 · validate-plan 0 · validate-traceability 0 (101/101, zero dangling) · validate-evidence 0 · `cargo deny check licenses` "licenses ok".

**Phase 1 ticket state:** W1-01a, W1-01b, W1-02, W1-03, W1-04a, W1-04b, W1-05a, W1-05b, W1-05c, W1-06, W1-07, W1-08 — all `done`. W1-05d (`ppu_vbl_nmi` 10/10) is `todo` and **does not gate Phase 1**: `ppu_vbl_nmi` appears only in **Phase 2**'s exit criteria, re-derived independently by the challenger from ROADMAP rather than taken from the ticket's own claim.

**Carried into Phase 2, explicitly, so none of it is lost:** W1-05d (`10-even_odd_timing`, the `$2001`-write-timing defect W1-05c proved separate) · W2-12 (five Tier-A CPU suites fetched but executed by nothing — `instr_test-v5` was labelled Tier A "every PR" while nothing ran it) · W2-04 (full-machine-state determinism, once `save_state` exists) · W2-10 + W2-11 (the two homebrew titles) · **R-05's phase gate is still honour-system only** — `validate-plan.mjs` derives claimable from `depends_on` alone and currently lists Phase 3 and Phase 4 tickets as claimable; RISKS.md names "plan.json phase gates" as the mitigation and nothing implements it. That is the single most valuable piece of unbuilt infrastructure on the board.

**Phase 2 is open.**

2026-08-06 W2-02 done — Mapper trait + MMC1(1), UxROM(2), CNROM(3). The trait lands per `docs/design/EMULATION_CORES.md` §2.4, NROM is extracted into it from its inline home in `system/mod.rs`, and the three new mappers implement PRG banking, CHR banking and MMC1's mirroring control. **Built to what these mappers exercise, not to the full §2.4 signature:** `ppu_a12`/`irq_pending` are MMC3's (**W2-03**) and `state_chunk` is the MAPR save-state chunk (**W2-04**) — left out rather than guessed at, following W1-02's precedent of declining to build this trait when only NROM existed because it would have been unvalidated scaffolding. CHR banking uses a materialize/push design (the mapper exposes its current 8 KiB window; the bus pushes it into the PPU's flat buffer) because §2.4's per-access PPU routing would have needed files outside scope; CHR-RAM banking is a documented narrow gap. **NO THIRD-PARTY ORACLE EXISTS**, established by evidence not assumption: Holy Diver Batman is unobtainable (W0-03's manifest note, plus the conductor walking the pinned aggregator's full recursive tree — 1448 entries, 290 ROMs, 64 suites, no such directory), and that aggregator holds nothing for UxROM or CNROM. Verification is therefore hand-assembled synthetic ROMs, the technique W1-07/W1-08 established, each written so a no-op mapper that ignores its registers is *caught*. **CONDUCTOR FIX — without it this ticket shipped dead code:** `system/cartridge.rs`'s gate still read `if header.mapper != 0`, rejecting every real MMC1/UxROM/CNROM file *before* `NesBus::new`'s new dispatch could run, so Brad's mapper-2 ROM would still have failed. The implementing agent found it, correctly declined to work around it (the file was outside its scope, and both workarounds it weighed would have created a hidden vacuity hole), and reported it blocked-with-evidence — that restraint is why this was a clean 3-line fix rather than an unpicking job. Fixed by adding the exact path plus an explicit `EMULATED_MAPPERS = [0,1,2,3]`, deliberately kept separate from rf-cart's `SUPPORTED_MAPPERS`, which answers the different question of which headers it can *parse* (it includes MMC3 for identification). That was the **eighth** self-blocking write_scope on this board; the **ninth** was the conductor's own — closing the agent's reported zero-coverage hole needed `system/tests/`, which write_scope omitted beside `system/mod.rs`. Recorded plainly: the pattern is not careless implementers, it is that write_scope is authored before anyone knows which files the work touches, and omitting a unit's own tests is its most repeatable instance. **Two new tests** close the hole through the real `NesRom::from_ines_bytes` entry point — the one `EmuStepper` and the app use — rather than a test-only constructor, exercising every dispatch arm. **A pre-existing test's premise expired and was retargeted, not deleted:** `unimplemented_mapper_is_rejected_even_though_rf_cart_parses_its_header` used *mapper 1* as its example ("rf-nes implements only mapper 0 in this ticket" — true at W1-02, false now), so it moved to mapper 4 with a comment saying why and to retarget it again when MMC3 lands. That distinction is what the re-baseline rule turns on: a premise that expired for a documented reason, versus an expectation edited to match whatever the code now does. MUTATIONS, both re-run independently by the conductor: reverting the gate to `!= 0` fails the production-path test (the defect reproduced mechanically); neutering `UxRom::cpu_write` fails 3 tests including the real-`Cpu`-driven integration fixture. **Canaries unregressed, from freshly regenerated evidence at `a608219` on a clean tree:** nes6502 2,560,000/2,560,000 · nestest 8991/8991 byte-exact, `first_divergence: null` · golden_frame_bg · golden_frame_sprites · sprite_hit_tests 11/11 · ppu_vbl_nmi 9/10 (`10-even_odd_timing` waived to W1-05d, untouched). Gate: all seven exit 0, **456 passed / 0 failed / 3 ignored** (was 423), `cargo deny check licenses` "licenses ok".

2026-08-06 W2-16 done — two misleading load diagnostics, both reported by Brad from a real session, both cases of the app lying about why it refused a file. (1) The unimplemented-mapper message still read "(NROM/mapper 0 only)" — false the moment W2-02 landed MMC1/UxROM/CNROM the same day. Now derived from `EMULATED_MAPPERS` instead of restated in prose, so it cannot drift again. (2) THE BIGGER ONE WAS THE CONDUCTOR'S OWN: W2-13's zip resolver sniffed entries through `Cartridge::load` and kept only `Ok(Nes)`, **discarding the error** — so an archive whose single entry is a real NES image with an unsupported mapper fell through to the generic "no recognizable ROM". The precise diagnostic had already been generated and was thrown away one layer up, which reads to a user as "your file is junk" when the truth is "this emulator doesn't support that mapper yet". DIAGNOSED FROM THE ACTUAL ARTIFACT, not guessed: `Marble Madness (USA).zip` holds one entry that is a valid **NES 2.0** image (flags7 & 0x0C == 0x08) declaring **mapper 7 (AxROM)** — flags6=0x70, PRG 8×16K, CHR-RAM, 131088 bytes exactly matching its header. rf-cart was correct throughout. The message now reads *"the zip archive's only NES image, 'Marble Madness (USA).nes', could not be loaded: unsupported mapper: 7 (AxROM)"*, **verified by running the real file through the real code path**, not only the synthetic fixture. NEITHER CHANGE ADDS MAPPER SUPPORT, and that is deliberate: mapper 7 is outside FR-CORE-025's planned set (0/1/2/3/4) and mapper 4 is W2-03. The generic no-ROM path is separately tested so the specific and generic cases stay distinguishable — without that, "always report the specific reason" could quietly collapse them. NFR-006 upheld: tests use a synthetic image declaring mapper 7, `git check-ignore` confirms the supplied ROM is covered by `/roms/`, and no copyrighted title appears in engine code. Gate: all seven exit 0, **458 passed / 0 failed / 3 ignored** (was 456); evidence regenerated on a clean tree at `194b3b0` — nes6502 2,560,000/2,560,000, nestest 8991/8991, sprite_hit 11/11, ppu_vbl_nmi 9/10.

2026-08-06 W2-03 done — MMC3 + A12 IRQ filtering. **`mmc3_test_2` 6/6** (1-clocking, 2-details, 3-A12_clocking, 4-scanline_timing, 5-MMC3, 6-MMC3_alt). Mapper coverage goes ~63% → **~91.5%** of the licensed NA library, completing FR-CORE-025's set. Implements bank-select, PRG/CHR modes incl. the A12-inversion bit, mirroring, PRG-RAM protect, and the four IRQ registers; adds A12 rising-edge detection filtered on a ≥3-CPU-cycle low period (nesdev — exactly 9 dots in this crate's lock-step architecture, cross-checked against Mesen2's `IsA12RisingEdge`); wires `irq_line` through the bus, finally replacing the trait default whose comment read *"A later ticket overrides this once a real IRQ source exists"*; and adds `4` to `EMULATED_MAPPERS` alongside its dispatch arm, deliberately not repeating W2-02's dead-code trap. **ZERO-REGRESSION PROOF IS THE FOUR PPU-TIMING-SENSITIVE CANARIES, not the two insensitive ones:** `ppu/sprites.rs` was substantially reworked — collapsing the eight sprite-fetch slots into a single instant at dot 257 put the first real A12 edge 3–4 dots early and failed `4-scanline_timing`, fixed by modelling hardware's actual per-dot cadence (8 slots × 8 dots, "garbage NT, garbage NT, PT-lo, PT-hi") — so `golden_frame_bg`, `golden_frame_sprites`, `sprite_hit_tests` 11/11 and `ppu_vbl_nmi` 9/10 all holding at their exact prior rates is what proves it, while nestest and the vector suite are structurally insensitive to PPU-internal change. The scanline IRQ is **analytic, not a recorded golden** (W1-04b's law): latch 5 must fire on scanline 4, with the value chosen so plausible off-by-ones land on 3 or 5 rather than coincidentally on 4. **THE IMPLEMENTING AGENT CORRECTED THIS TICKET'S BRIEF AND WAS RIGHT** — worth recording as the opposite of what a green-report culture produces. The brief asserted disabling the A12 filter would fail `3-A12_clocking`; it does **not**, re-verified independently by the conductor, because that sub-ROM disables rendering and clocks A12 only via widely spaced manual `$2006`/`$2007` access, never producing a short low period. The mutation *is* caught — by `2-details` (code `$08`) and `4-scanline_timing` (code `$04`), which exercise real per-tile rendering. The filter is genuinely tested; the brief named the wrong sub-ROM. Second mutation also re-run independently: forcing `irq_line()` false fails both analytic IRQ tests, proving delivery is wired rather than merely computed inside the mapper. **CONDUCTOR FIX:** the agent retired a test whose premise had expired (with MMC3 landed, `EMULATED_MAPPERS` and rf-cart's `SUPPORTED_MAPPERS` are now identical, so `UnimplementedMapper` is unreachable from parsing) and flagged that this left the variant with zero coverage. That mattered more than it looked — the variant's *message* is what a user reads when a ROM is refused, and W2-16 had just fixed it with no test of its own; added one constructing the variant directly and asserting the message names both the offending mapper and every emulated one, so it also fails if a hard-coded list is reintroduced. A stale doc reference to the removed test was fixed too. **KNOWN GAP, reported not hidden:** `mmc3_irq_tests` is now manifest-wired (6 artifacts, same already-pinned aggregator commit) and fetches/hash-verifies clean, but is not asserted in-crate — it uses an older devcart result protocol (zero-page result byte + infinite print loop) rather than blargg's `$6000`/DE-B0-61 signature the harness expects. Not an emulator defect; MMC3 is covered 6/6 by `mmc3_test_2`. Wiring it needs a small harness variant — a natural fit for W2-12. Gate: all seven exit 0, **481 passed / 0 failed / 3 ignored** (was 458); evidence regenerated on a clean tree at `96d8262`.

2026-08-06 W2-17 done — **AxROM (mapper 7)**; Marble Madness runs. A whole 32 KiB PRG window at `$8000-$FFFF` with **no fixed bank** (the difference from UxROM most likely to be got wrong by analogy — it has its own test asserting *both* halves follow the bank), plus single-screen mirroring from register bit 4. Requested by Brad after a real mapper-7 title was refused. **Small only because W2-02 already paid the cost:** `Mirroring::OneScreenLower`/`OneScreenUpper` come from no iNES header field and exist solely because MMC1 needed runtime mirroring control; they were already implemented *and* tested in `ppu/mem.rs`, so this mapper needed **no PPU change at all** — unlike CNROM (which forced CHR routing) or MMC3 (which forced A12 detection and a sprite-fetch rework). **THE TWO-LIST TRAP WAS CAUGHT THIS TIME RATHER THAN SHIPPED:** a mapper is reachable only if *both* rf-cart's `SUPPORTED_MAPPERS` (which gates first) and rf-nes's `EMULATED_MAPPERS` contain it — W2-02 shipped three mappers dead because only one moved. Both move here, and the mutation proves the requirement is genuinely tested: reverting rf-cart's list alone fails `every_emulated_mapper_loads_through_the_production_path` with the exact user-visible message. **SRS AMENDED, flagged not slipped in:** FR-CORE-025 gains AxROM(7) (coverage ≈91.5% → ≈93%) in the *same commit* as the citing ticket, per `validate-traceability`'s F2 ordering law — and an SRS amendment is a bigger act than amending a ticket's acceptance, so it is recorded as such. **FIELD-EQUIVALENT VERIFICATION against the real artifact**, not only synthetic fixtures: `Marble Madness (USA).zip` resolves out of the archive (131,088 bytes), loads into `EmuStepper`, and runs 120 frames rendering real output — it boots and draws, not merely parses. No ROM bytes entered git (`/roms/` gitignored, NFR-006). **A THIRD TEST EXPIRED THE SAME WAY, and the pattern is now named:** *"the currently unsupported mapper" is a premise that dies every time a mapper lands.* W2-02 retargeted one off mapper 1, W2-03 retired one off mapper 4, and this broke W2-16's off mapper 7. Retargeted to **mapper 5 (MMC5)**, which `EMULATION_CORES.md` §2.4 lists as *explicitly deferred* alongside MMC2/4 — out of scope by design rather than merely not-yet-done, while rf-cart still *names* it, which is what that test needs. Should not require a fourth lap. Gate: all seven exit 0, **487 passed / 0 failed / 3 ignored** (was 481), `cargo deny` "licenses ok"; evidence regenerated on a clean tree.

2026-08-06 W2-18 done — **frame pacing**; the emulator now runs at NTSC speed. Raised by Brad ("what about speed do we keep the global timers accurate"), and the honest answer was that two different things had diverged: **emulated** timing was already accurate and proven (nestest 8991/8991 byte-exact, nes6502 2,560,000/2,560,000, `mmc3_test_2` 6/6 incl. the A12 filter), while **wall-clock pacing did not exist at all** — the core thread emulated a frame, sent it, and immediately began the next; the loop's only sleep was the *paused* idle path. Measured on Alter Ego: **113 fps debug (1.9× real speed** — matching Brad's "playable but quick" report**) and 1132 fps release (18.8×**, unusable**)**. After: **60.0 fps debug, 60.3 fps release — 1.00× NTSC both**, measured through the real core thread rather than the unit. **PACING WAS ASSUMED BY FOUR DESIGN DOCS AND IMPLEMENTED IN NONE:** FM-07 throttles a plugin to "protect frame pacing", PLUGINS.md repeats it, RENDERER.md prefers Fifo/vsync, and **FR-ENH-008 literally defines loading-skip as "disabling frame pacing without altering simulation"** — you cannot disable what was never built. Same class as R-05's phase gate: a control living in prose only. **INTERIM BY DESIGN, and the module says so:** the documented end-state is an audio-driven clock (rf-audio's cpal ring + dynamic rate control resampling ±0.5% against buffer fill, W2-05, behind W2-01a → W2-01b), which is right because the audio device's consumption rate cannot drift against itself and is what FM-02's underrun mitigation assumes. W2-05 subsumes this; shipping it now beat leaving release 18.8× too fast for three tickets. **Deadline-based, not sleep-per-frame**, because the two failure modes pull opposite ways: a fixed sleep accumulates every scheduler overshoot forever (drift), while a pure deadline owes hundreds of frames after a stall and then free-runs repaying them (death spiral, seen by the user as unwanted fast-forward). Solved with an absolute deadline advanced by exactly one period, plus a 34 ms `MAX_LAG` past which the debt is dropped. The pacer holds **no clock of its own** — every method takes `now` — so all 8 tests use synthetic timestamps and none sleeps. **DETERMINISM IS UNAFFECTED, structurally:** pacing gates *when* `tick_running_with_input` is called, never what it is called with; `validate-arch`'s FR-CORE-003 wall-clock lint greps only the core crates and this is the app shell; and the release 10k-frame double-run pair was re-run after the change (2 passed, unchanged) — that suite drives `EmuStepper` directly and never constructs a pacer. MUTATION: deleting the `MAX_LAG` resync branch fails the one-second-stall test, which asserts the next frame is paced normally rather than being one of ~60 catch-up frames. **FOUR TESTS WERE NAIVE, NOT THE CODE** — same trap as W2-15's, recurring within a day: the first drafts called `next_delay` exactly *at* the deadline and expected a full period, but the return is time-*until-due*, so arriving on time correctly means "run now, wait zero". Rewritten to model the real loop, reasoning kept in the test doc. Gate: all seven exit 0, **495 passed / 0 failed / 3 ignored** (was 487); `validate-evidence` green with no regeneration, itself confirming nothing under `crates/rf-nes` was touched.

2026-08-06 W3-05a done — **sprite-limit bypass overlay: the first enhancement feature.** An opt-in, **off-by-default** (law 6) overlay draws the sprites the 8-per-scanline limit dropped, so a crowded scanline stops flickering. The accuracy path still drops the 9th sprite exactly as hardware does — the overlay is a *parallel record* of what was dropped, composited over the finished frame. Requested by Brad ("no flashing"), split out of W3-05 whose full closure is 29 pts including authoring a cc65 platformer as the oracle. **THE SUBTLE CORRECTNESS POINT, and the best thing in this ticket:** overlay pattern fetches go through a new `Ppu::chr_peek` rather than `mem_read`, because `mem_read` unconditionally calls `observe_ppu_bus_address` — the A12 rising-edge filter **MMC3's scanline IRQ counter depends on** (W2-03). Had the overlay used `mem_read`, merely *enabling* the enhancement would have clocked MMC3's IRQ counter and desynchronised every MMC3 game's raster effects: an enhancement silently corrupting the simulation, exactly what law 6 exists to prevent, and **invisible to any test that only compares pixels**. `mmc3_test_2` 6/6 is a real canary here, not decoration; the conductor re-ran that mutation independently (reverting `chr_peek`→`mem_read` fails the A12 test). **THE IMPLEMENTING AGENT CORRECTED THE CONDUCTOR'S BRIEF FOR THE SECOND TIME THIS SESSION** (W2-03 was the first) and was right again: the brief specified `EmuStepper::state_hash()` compared frame-by-frame as the mode-invariant proof, but that check is **insufficient** — `state_hash` covers CPU regs/WRAM/OAM/PRG-RAM/cycles and **excludes PPU internals by design**, a limitation the conductor documented in W1-07 and then wrote a brief that inherited. Verified independently: injecting a status-flag perturbation fails the agent's own field-by-field PPU comparison ("status ($2002) must be identical") while the `state_hash` test the brief asked for keeps passing. The agent added the stronger check unprompted and kept the weaker one as the requested formality, labelling which is which. *Conductor note on method:* the first two attempts at that mutation were no-ops — one OR-ed a flag the >8-sprite fixture already sets legitimately, the other used a regex that didn't match the real signature — and a less careful check would have wrongly concluded the tests were vacuous. **Verify a mutation actually applied before trusting its result.** **AN ORDERING BUG WAS FOUND AND FIXED, not shipped as a known gap:** reading the evaluation-time overlay buffer (dot 65) instead of a dot-257 latched copy tears mid-scanline, because evaluation runs partway through the very scanline being emitted — x<64 would show the previous line's overlay, x≥64 the current one. The accuracy path never has this problem because its latch already happens at dots 257–320. Fixed with `overlay_active_sprites` mirroring `active_sprites`, covered by a dot-driven regression test verified to fail pre-fix. **CONTRACT CHANGE, minimal and backward-compatible:** `CoreSink` gains `overlay_scanline` as a **default no-op**, so `PpuPixel`/`video_scanline` stay untouched and the sink remains accuracy-exact per Brad's 2026-08-03 ruling; its doc warns wrapping sinks must forward it, and the conductor verified `stepper.rs`'s `CountingSink` does. **NOT VERIFIED AND NOT CLAIMED:** intentional-blink preservation — without RF-Scroller's engineered scenes there is no automated check that deliberate flicker (invincibility frames, low-health warnings) survives the bypass; that stays a human check until W3-05 + W2-10. Gate: all seven exit 0, **505 passed / 0 failed / 3 ignored** (was 495); canaries hold with the PPU's sprite code edited — sprite_hit 11/11, both golden frames, nestest 8991/8991 byte-exact, nes6502 2,560,000/2,560,000, ppu_vbl_nmi 9/10, mmc3_test_2 6/6.

2026-08-06 W3-01 BLOCKED after two stalls — wgpu original pipeline. Both subagent attempts hit the 600 s watchdog and **left the working tree completely clean**: zero files between them, the second despite an explicit instruction to land work incrementally. Per PLAYBOOK's block-note discipline ("a ticket blocked twice parks for a human — no third unattended attempt") it is parked, but with the cause narrowed rather than merely reported. **THE ENVIRONMENT IS NOT THE BLOCKER**, established by compile-probe rather than inferred: a scratch binary requesting a headless wgpu adapter and device succeeds here — 1 adapter, **Metal / Apple M5 Max**, `request_adapter` and `request_device` both `Ok`, no hang. So a stall is a *blocking call*, not a missing GPU — and attempt 1's own last words point straight at it: it had the palette pass working "end-to-end on real Metal hardware" and stalled immediately on *"verify the device-loss callback mechanism"*, i.e. almost certainly waiting on a device-lost callback that never fires, or a `map_async`/`device.poll` readback deadlock. **Milestone 4 is the hazard; milestones 1–3 are not.** **WHAT ELSE THE INVESTIGATION FOUND, and why it likely cost both agents their time:** wgpu 29's API differs from every pre-29 idiom — and therefore from training data — in three ways, each a *compile error* rather than a loud failure: `InstanceDescriptor` has **no `Default` impl** (use `new_without_display_handle()`, which is exactly the headless constructor this ticket needs); `Instance::new` takes the descriptor **by value**; and `enumerate_adapters` returns an **`impl Future`**, not a `Vec`. The conductor hit all three in sequence while probing, each costing a build cycle. All three plus a **verified-working headless skeleton** are now recorded in `docs/TECH_STACK.md`'s new "wgpu 29 API traps" section, so a third attempt starts from working code rather than rediscovering them — CLAUDE.md law 2 paying off exactly as intended, just paid by the conductor after the fact instead of by the implementer up front. Already committed and reusable: the pinned `wgpu = "29.0.4"` dep with the one-wgpu invariant verified empirically (`grep -c '^name = "wgpu"$' Cargo.lock` == 1, resolving to 29.0.4 — a direct pin unifies with egui-wgpu's requirement and does **not** reinstate the two-version trap) and a warm build cache (cold build measured at 26.8 s, ruling out build time as the stall cause). Gate green at park: fmt 0 · arch 0 · plan 0 · traceability 0 · evidence 0 · 505 passing.

2026-08-07 W3-01 attempt 3 — milestones 1, 2, 4 landed; milestone 3 not attempted, reported not silently skipped. Third attempt, human-authorized (PLAYBOOK's two-attempt rule) after the device-loss hazard that killed attempts 1-2 was split out to **W3-01a**, out of this ticket's scope. **Milestone 1 (palette pass + golden hash):** `crates/rf-renderer/src/gpu.rs` (headless adapter/device acquisition, `GpuContext::request_headless() -> Result<_, GpuUnavailable>`) + `src/original_pipeline.rs` (`IndexedFrame`, `PalettePass`: R8Uint texture upload → fullscreen-triangle render pipeline, `textureLoad` against a 64-entry storage-buffer LUT → RGBA8 target → bounded-timeout readback) + `src/shaders/palette.wgsl`. `crates/rf-harness/tests/golden_frame_gpu.rs` exercises the real pipeline against a synthetic 256×240 diagonal-stripe frame (covers all 64 palette entries) with two independent checks: every readback pixel re-verified against the CPU oracle (`palette_index_to_rgb`, never touches the GPU shader) every run, plus a frozen SHA-256 literal of the RGBA8 bytes (measured once on Metal/Apple M5 Max) as the actual golden-regression gate — the CPU-oracle check alone cannot catch a corrupted LUT (both sides move together), only the frozen literal can, which is why both exist. **MUTATION VERIFIED**: swapping `NES_PALETTE[$00]`/`[$01]` in `crates/rf-renderer/src/palette.rs` flips the golden-hash assertion from pass to fail (`7a6a00b6...` → `d1b71489...`), restored and confirmed byte-identical by SHA-256 of the source file before/after. **Milestone 2 (palette to data):** the `NES_PALETTE` literal moved to a checked-in `crates/rf-renderer/assets/nes.pal` (192 bytes, unchanged values) decoded at compile time via a `const fn` (`decode_pal`) — zero runtime cost, single source of truth. `src/bin/gen-pal` is the generator (extracts the 64-entry no-emphasis slice from an upstream `.pal`), round-trip verified byte-identical against the checked-in asset. **Re-ran the milestone-1 golden hash unchanged after the move — proof the move was lossless**, exactly as intended. **Milestone 4 (CI/doc alignment + mechanical guard):** RENDERER.md §7 corrected — CI's `WGPU_BACKEND=gl` is OpenGL/**llvmpipe**, not Vulkan/Lavapipe as an earlier draft implied; kept `gl` (decided on its merits: the palette pass is a plain render pipeline with no compute-shader requirement, and llvmpipe ships in `ubuntu-latest`'s stock Mesa with no extra `apt` packages) and documented why. The golden-hash's cross-backend claim is stated as *derived from* RENDERER.md §7's bit-exactness argument, not yet independently observed past Metal — CI's first green run on llvmpipe is what confirms it; a red run there is flagged as a cross-backend question first, not automatically a regression. `scripts/validate-arch.sh` gained rule 5, the one-wgpu invariant made mechanical (`grep -c '^name = "wgpu"$' Cargo.lock` == 1) rather than an honour-system sentence in HANDOFF.md. `docs/TECH_STACK.md`'s GPU row amended per the W3-01 ruling (direct pin in `rf-renderer`, lockstep with egui, purpose preserved) and its "wgpu 29 API traps" table extended with the four more traps found completing the readback path the original skeleton stopped short of: `PollType` replacing `Maintain` (bounded `timeout: Some(_)` — the anti-hang mechanism itself), the `TexelCopy*` renames, `PipelineLayoutDescriptor::bind_group_layouts` becoming `&[Option<&BindGroupLayout>]` with `immediate_size` replacing `push_constant_ranges`, and `RenderPassColorAttachment`'s new `depth_slice` field. **Milestone 3 (scale pass) deliberately not attempted**: RENDERER.md §7 is explicit that anything past the 1× buffer is not CI-hashable (shader/scale output differs per driver) — verifying a scale pass needs a reference-image-with-tolerance mechanism this ticket never scoped, and landing an unverified scale pass would convert a clean "not attempted" into "attempted, correctness unknown," which is worse. Left for a follow-up ticket alongside W3-01a. **W3-05a's overlay compositing untouched and still verified**: `frame.rs` (the CPU blit path `overlay_scanline`/`FrameBuffer` this ticket did not touch) — all 6 of its tests still pass. Gate, all re-run independently this session: `cargo fmt --all --check` 0 · `cargo clippy --workspace --all-targets -- -D warnings` 0 · `cargo test --workspace` 0 (**507 passed / 0 failed / 3 ignored**, +2 over the pre-ticket 505: `gpu::tests::request_headless_does_not_panic_either_way` + `palette_pass_golden_hash`) · `scripts/validate-arch.sh` 0 (`arch OK`, including the new rule 5) · `node scripts/validate-plan.mjs` 0 · `node scripts/validate-traceability.mjs` 0 (101/101, zero dangling) · `node scripts/validate-evidence.mjs` 0, **green with no regeneration** (confirms nothing under `crates/rf-nes` was touched) · `cargo deny check licenses` 0 ("licenses ok", covers the new direct `pollster` dep). `grep -c '^name = "wgpu"$' Cargo.lock` == 1, held throughout. Not committed and ticket not closed — per this attempt's brief, the conductor owns status mutation and re-runs the gate independently.

2026-08-07 W3-01 done (attempt 3, after two stalls) — **wgpu original pipeline + headless golden frames.** The GPU palette pass lands: indexed frame → R8Uint upload → LUT palette pass → RGBA8 → bounded readback → SHA-256, with the palette moved out of a Rust literal into a checked-in `.pal` asset plus a `gen-pal` generator, so palette research never touches shaders. **THE STALLS' ACTUAL ROOT CAUSE, found and fixed at the source:** wgpu 29 replaced `Maintain` with `PollType`, and `Device::poll` must be given a **bounded** `timeout: Some(_)` — `timeout: None` blocks forever. That is the readback deadlock that killed attempts 1 and 2, and it sits exactly where attempt 1 reported freezing ("verify the device-loss callback mechanism"). The conductor's TECH_STACK skeleton got instance/adapter/device right but stopped short of the readback — precisely the gap the earlier attempts fell into. Attempt 3 verified **four more** breaking changes against the vendored source and recorded them all: `Maintain`→`PollType` with bounded timeout, `ImageCopy*`→`TexelCopy*`, `PipelineLayoutDescriptor::bind_group_layouts` now `&[Option<&BindGroupLayout>]` with `immediate_size` replacing `push_constant_ranges`, and `RenderPassColorAttachment` gaining a required `depth_slice`. **Seven verified wgpu-29 API breaks now sit in `docs/TECH_STACK.md` where the next renderer ticket will find them** — CLAUDE.md law 2 turned into durable artefact rather than a lesson relearned. **THE ONE-WGPU INVARIANT IS NOW MECHANICAL:** `scripts/validate-arch.sh` gained rule 5 (`grep -c '^name = "wgpu"$' Cargo.lock` == 1), replacing an honour-system sentence in HANDOFF — which stopped being reliable the moment `rf-renderer` became the second wgpu-pulling crate. Conductor mutation-verified it: appending a fake second wgpu entry fails the gate. CI/doc conflict resolved deliberately rather than by matching strings: kept `WGPU_BACKEND=gl` (llvmpipe ships in stock `ubuntu-latest` Mesa; the palette pass needs no compute shader) and corrected RENDERER.md's "Lavapipe" wording, since Lavapipe is the **Vulkan** rasteriser — reasoning recorded in the doc. **Conductor verification:** the golden test genuinely *runs* here (Metal adapter present) and its skip path prints a distinguishable `SKIP` line — the exact failure mode the Phase 1 challenger caught for real. MUTATION: corrupting the `.pal` **data asset** (two swapped bytes, not the Rust literal) flips the golden hash pass→FAIL, so the asset is load-bearing rather than decorative. **GOLDEN-HASH HONESTY, flagged by the agent rather than glossed:** the frozen SHA-256 was measured once on Metal and is documented as *derived from* the bit-exactness argument (integer LUT lookups, no filtering, no sRGB math on the 1× buffer), **not** as cross-backend-observed; CI's first llvmpipe run confirms or flags it, and an independent CPU-oracle pixel check that never touches the GPU shader makes a backend disagreement distinguishable from a logic bug. **SCALE PASS SPLIT TO W3-01b** — the agent declined to build it and said why: RENDERER.md §7 makes post-1× output non-hashable across backends, so no mechanism in this repo can gate a scaled frame, and "landing an unverified scale pass would have converted a clean not-attempted into attempted-correctness-unknown, which is worse". W3-01b is scoped as scale pass **plus** the reference-image tolerance harness that can check it. This is W3-01's second split (W3-01a took device-loss) and is flagged as such. Gate: all seven exit 0, **507 passed / 0 failed / 3 ignored** (was 505), `cargo deny` "licenses ok", evidence green with no regeneration.

2026-08-07 W3-03 attempt 1 — BG/sprite layer extraction + debug view, landed but not closed (agent brief: conductor owns status mutation). `crates/rf-renderer/src/layers.rs` adds `LayeredFrame`, a `CoreSink` mirroring `FrameBuffer`'s shape that buckets every `PpuPixel` into two independently renderable RGBA buffers using `PixelLayer` alone — `bg_rgba` (`Backdrop` + `Background`, any plane index) and `sprite_rgba` (`Sprite`) — deliberately **not** `RENDERER.md` §3's `SceneGraph`/`ExtractedBg`/`SpriteSet` (that's `rf-enhance`'s `SceneComposer` output, still a stub with no second consumer to inform its shape — the ticket's own scope fence). Each buffer is explicitly transparent wherever the *other* layer drew that scanline, not merely left stale, so isolation holds pixel-for-pixel. `crates/retroforge/src/core_thread.rs` adds a private `DualSink` fanout (forwards `video_scanline` to both `FrameBuffer` and `LayeredFrame`; `overlay_scanline` forwards **only** to `FrameBuffer` — W3-05a's de-flicker overlay stays exactly where it is, migrating it is W3-05's job) wired at all three `EmuStepper` call sites, plus two new `FrameMsg` fields populated every frame. `crates/retroforge/src/app.rs` adds a "Layers (debug)" checkbox + `egui::Window` showing both layers as separate egui textures side by side — acceptance criterion 2. `rf-core-api` **not touched** — `PixelLayer`/`PpuPixel` already carried everything needed. **MUTATION VERIFIED**: routing sprite pixels into the BG buffer instead of the sprite buffer flips 2 of 8 `layers` tests from pass to FAIL; restored and confirmed byte-identical by SHA-256 before/after. W3-01's golden hash (real GPU run on this Metal host, not a skip) and all 6 of `frame.rs`'s W3-05a overlay tests plus all 3 `sprite_overlay_mode_invariant.rs` tests re-ran unchanged and pass — neither file touched. Gate, all re-run this session: `cargo fmt --all --check` 0 · `cargo clippy --workspace --all-targets -- -D warnings` 0 · `cargo test --workspace` 0 (**516 passed / 0 failed / 3 ignored**, +9 over the pre-ticket 507) · `scripts/validate-arch.sh` 0 (arch OK, wgpu count still 1) · `node scripts/validate-plan.mjs` 0 · `node scripts/validate-traceability.mjs` 0 (101/101, zero dangling) · `node scripts/validate-evidence.mjs` 0, green with no regeneration. No new dependency added (`Cargo.lock` zero diff), so `cargo deny` not run. **Self-review fix before reporting:** the `core_thread.rs` wiring test was first written vacuous (length-only assertion, which `LayeredFrame::new()`'s pre-allocation passes even with the `layers` forward silently dropped) — fixed to assert real opaque-pixel content on the second `StepFrame` (the first is the pre-render-scanline boot artifact, per `stepper.rs`'s own documented trap) and mutation-verified at that seam too (commenting out the forward makes it FAIL). Also added an explicit "deliberate limitation" paragraph to `layers.rs`: `CoreSink::video_scanline` is already occlusion-resolved (one `PpuPixel` per x), so `bg_rgba` has sprite-shaped holes and `sprite_rgba` never shows a sprite drawn behind an opaque BG pixel — real information loss versus RENDERER.md §3's eventual atlas-based extraction, not a bug here. **Honestly flagged, not silently passed over:** acceptance criterion 2 (debug view) has zero automated coverage — `app.rs`'s checkbox/window/texture code is compile-verified only, never exercised in a running window this session (PLAYBOOK's manual-checklist allowance for UI tickets applies); `pump_core_events` now does two unconditional 240 KB buffer clones + two texture uploads per frame regardless of whether the debug window is shown (unquantified cost, a possible follow-up); `Background(n)` planes all collapse into one bg bucket (no loss for NES, would be lossy if reused for a future multi-plane SNES core). Gate re-ran clean after the fixes, counts unchanged (516/0/3 — the fix renamed/strengthened one test rather than adding one). Not committed; ticket left `in_progress` per this attempt's brief.

2026-08-07 W3-03 done — **layer/sprite extraction**, second piece of the enhancement spine. `LayeredFrame` (a `CoreSink` mirroring `FrameBuffer`'s shape) buckets every `PpuPixel` into independently renderable BG and sprite RGBA buffers using only `rf_core_api::PixelLayer`. The property that makes it real is **per-pixel exclusivity**: a pixel routed to one layer is written opaque there *and* explicitly transparent in the other at the same offset, so a debug view of either buffer alone shows a genuinely isolated layer rather than stale content from a previous frame's occupant. **`rf-core-api` was NOT touched** — `PixelLayer`/`PpuPixel` already carried everything, so the public contract took no new commitment. **THE SCOPE FENCE HELD:** no `SceneGraph`/`ExtractedBg`/`SpriteSet` was built. Those are ENHANCEMENT_RUNTIME §7's, produced by rf-enhance's still-stubbed `SceneComposer` and arriving via W4-01's event bus; building them speculatively would have been the same "unvalidated scaffolding" W1-02 declined for the `Mapper` trait, and for the same reason — no second consumer yet to inform the shape. MUTATION re-run independently: routing sprite pixels into `bg_rgba` fails `sprite_pixel_appears_in_sprite_layer_and_not_in_bg_layer` and `mixed_row_splits_bg_and_sprite_pixels_independently` — names that matter, since they assert exclusivity rather than the near-vacuous "both layers non-empty" the brief warned against. *Conductor method note, second occurrence this session:* the first mutation attempt didn't match the real code and silently changed nothing, reporting a false pass — **always confirm a mutation applied before trusting its result.** **THE AGENT'S OWN SELF-REVIEW CAUGHT A VACUOUS TEST:** its first `core_thread` wiring test asserted only buffer *length*, which passes even if `DualSink` silently drops the layer sink; it found that itself, rewrote it to assert real opaque-pixel content on the **second** `StepFrame` (the first being the documented pre-render boot artifact — the same trap W2-15 and W1-06 both hit), and verified the fanout removal makes it fail. **PERF MEASURED, NOT SPECULATED:** the agent flagged that `DualSink` and the two extra `FrameMsg` buffers are unconditional — every frame pays the split plus two ~240 KB clones whether or not the window is open. Measured through the real core thread on Alter Ego: **60.0 fps debug (0.998× NTSC), 60.2 release (1.003×)** — fully absorbed inside W2-18's 16.64 ms budget even in the tightest build, so not a regression, but headroom a slower host or heavier scene would want. Filed as **W3-03a** rather than conductor-fixed: the conductor-fix precedent covers *defects*, and this is an optimisation of correct, tested, measured code. **KNOWN GAP:** criterion 2 (debug view) is **compile-verified only** — there is now a "Layers (debug)" checkbox opening a side-by-side BG/sprite window, but nobody has looked at it; same manual-checklist situation as W1-06. Criterion 1 is fully covered by 8 isolation tests. Also documented as a real limitation of *this* approach rather than a bug: `video_scanline` is already occlusion-resolved (one `PpuPixel` per x), so `bg_rgba` carries sprite-shaped holes and `sprite_rgba` cannot show a sprite hidden behind opaque background — recovering that needs the atlas-based extraction RENDERER §3 describes. Gate: all seven exit 0, **516 passed / 0 failed / 3 ignored** (was 507).

2026-08-07 W4-00 done — **rf-nes emits CoreEvents**, the producer half of a contract that had none. W0-04 shipped `CoreEvent` + `EventMask` as a versioned rf-core-api contract; nothing ever emitted them, and three tickets were queued behind it (W4-01's bus, W4-03a's stitcher, W4-06a's event viewer) — a gap found while pre-flighting W4-01, which would otherwise have built a bus with neither producer nor consumer. Now emitting: `FrameStart`, `FrameEnd`, `VblankStart`, `Scanline`, `ScrollWrite` (loopy `t`/`x` decoded to pixel coords), `OamRewrite`, `MapperIrq`, `DmaStart` — every one `EventMask`-gated. **`rf-core-api` untouched, no new dependency** (`Cargo.lock` zero diff): the contract was already complete. **DESIGN CALL WORTH KEEPING:** a *single* shared event FIFO that `NesBus` also pushes into, rather than two queues drained separately — that preserves cross-source ordering (`MapperIrq` vs `ScrollWrite` on the same scanline), which is exactly what W4-03a needs to attribute a mid-frame split. Wrong here would have been invisible now and expensive later. **THE HAZARD WAS NAVIGATED, re-verified independently:** every emission reads only already-in-hand register state and none touches `mem_read`/`chr_peek` or any bus-observing accessor. Conductor mutation: injecting a side-effecting `read_untimed($2007)` at the `MapperIrq` emission fails the non-perturbation test — the W3-05a hazard class (an enhancement silently clocking MMC3's A12 counter, invisible to pixel comparison) now mechanically guarded rather than merely avoided. Non-perturbation uses the **strong** check as required, not `state_hash`: field-by-field comparison of `status`/`v`/`t`/`x`/`w`/scanline/dot/frame counters/line buffer **plus the A12 trio**, and at bus level `master_cycle`/RAM/open bus/PRG-RAM/DMA stall/NMI latch/IRQ line/OAM — with a dedicated test proving the workload actually reaches all eight variants, so a perturbation test cannot pass by never exercising what it guards. **TWO SELF-CAUGHT ERRORS ARE THE BEST PART:** the agent's first bench was invalid (never drained the event queue, so unbounded per-iteration `Vec` growth dominated — CI ±75%, sign-flipped means); it noticed, fixed it, and re-ran a proper A/B (git worktree at `b30584a`, shared target dir, criterion baselines), reporting both arms as-is — scroll writes `[-0.97%, -0.15%, +0.67%] p=0.73` "no change detected", frame tick within noise. And one of its own mutations was **vacuous** — a call injected inside a `for _ in 0..take_a12_edges()` body does nothing since the range is evaluated once — which it found, stated, and replaced with one that genuinely fails. That is the third self-caught vacuous test this session. Documented gaps rather than silent omissions: `$2006`-driven mid-frame splits and individual `$2004` writes are not emitted (handed to W4-03a, the ticket that will discover whether they matter); `MemWatch` is debugger-configured, not hardware-produced. **CONDUCTOR ERROR WORTH RECORDING:** the closing `plan.json` edit put seven conductor notes into `acceptance` instead of `notes` (`rindex` matched the wrong array terminator) and was committed before `validate-plan` was re-run; the first repair guessed at boundaries and produced invalid JSON. Restored from git, redone against printed line indices with per-comma assertions — one of which fired on a wrong assumption and aborted before writing. Lesson: plan.json's 1-space indent and `\uXXXX` escaping rule out a JSON round-trip, so structural edits need exact indices confirmed by inspection, never pattern matching. Gate: all seven exit 0, **526 passed / 0 failed / 3 ignored** (was 516); evidence regenerated on a clean tree; canaries green including **mmc3_test_2 6/6**.

2026-08-07 W4-01 attempt 1 — event bus + FrameBundle + subscriptions, landed but not closed (agent brief: conductor owns status mutation). **`FrameBundle` lands in `rf-core-api`** per the claim note's placement ruling: `frame_count`/`width`/`height`/`video: Vec<PpuPixel>`/`events: Vec<CoreEvent>` only — `audio` and `state_snapshot_refs` (both named in ARCHITECTURE §6's sketch) deliberately omitted as speculative (no consumer for either exists: `rf-audio` is an empty stub, and `StateView` is borrowed/`<'_>` so it cannot live in an owned triple-buffered value until `rf-nes` implements `EmulatorCore::state_view()`, itself out of scope). `FrameBundleBuilder` (a `CoreSink` accumulator, deliberately no-ops `overlay_scanline` so `FrameBundle::video` stays accuracy-exact) and `TripleBufferWriter`/`TripleBufferReader` (hand-rolled, `Arc`-swap-per-slot, `Mutex`-guarded only for the O(1) swap itself — chosen over a crate dependency) round out `rf-core-api`'s addition; `CoreEvent::mask_bit()` added to `event.rs` for subscription filtering. **`rf-enhance` gets its first real content**: `bus::FrameSubscriber` (`EventMask`-filtered view over a cloned `TripleBufferReader<FrameBundle>`) — deliberately stops short of `SpriteHistorian`/`ScrollTracker`/`EnhancementRuntime`, same scope fence W3-03 drew around `SceneGraph` (no second consumer yet). **`core_thread.rs`**: `DualSink` renamed `FanoutSink` (third leg added), `bundle_builder`/`bundle_writer` wired at all three `EmuStepper` call sites, `CoreHandle.frame_bundle: TripleBufferReader<FrameBundle>` exposed for render/debug threads to clone independently. **PERF MEASURED, NOT ASSUMED** (W3-03a's own precedent): through the real core thread on a sprite-rendering fixture, **60.11 fps debug, 60.08 fps release** — fully absorbed inside W2-18's 16.64 ms budget, no regression. **Mode-invariant harness** (`retroforge::mode_invariant`, criteria 3+4): corpus is exactly one entry (W3-05a's overlay) per the claim note's honesty constraint — the mechanism (N-ROMs-x-M-frames runner keyed by a `CorpusEntry::enable_enhancement` hook called every frame, matching ARCHITECTURE §8's per-frame `on_frame`) is real and built for W3-05/W4-03a to add entries without touching `check`. **Strong check**: `state_hash` plus a SHA-256 over the full indexed `Vec<PpuPixel>` stream (`FrameBundleBuilder`'s own accumulator, reused rather than a second bespoke sink) — chosen over hashing resolved RGBA specifically because RGBA collapses `sprite_id`/`priority`/`layer` into color, proven directly (`hash_indexed_video_is_more_precise_than_a_resolved_rgb_hash_would_be`: two pixels sharing a `palette_index` but differing in those fields hash differently). **HONEST LIMIT, found empirically and reported rather than argued past** (advisor caught the first, weaker draft before it shipped): a live demonstration of "video_hash catches a divergence `state_hash` structurally cannot" was attempted via an out-of-band `$2001` (PPUMASK) bus poke and produced the *opposite* of the intended shape — `state_hash` diverged (from the poke's own cycle cost: `NesBus::write`'s source, read not modified, ticks `master_cycle` on every write except `$4014`) while `video_hash` did not (the divergence surfaced before any rendering-visible frame). Read directly: **no externally-reachable perturbation can be constructed that `state_hash` misses**, because the only available primitive (`EmuStepper::poke_bus`, routed through already-public `rf_nes::CpuBus::write`) always taints `master_cycle`. The sharper claim stays proven only by W4-00's own in-`rf-nes` test (a zero-cost direct field write), out of this ticket's scope to duplicate. Mutation-test #1 was redone with a legible WRAM poke (`$0000`, a byte the fixture ROM never touches) instead, correctly caught by `state_hash` and documented as such — no false claim shipped. **R-F4**: `dump_divergence_evidence` reuses the existing `.rfreplay` format (`rf_input::ReplayRecorder`) for the replay slice rather than inventing one; wired into the real CI-gating test (not just the harness self-tests) so an actual regression dumps evidence before panicking; `.github/workflows/ci.yml` gained an `if: failure()` `actions/upload-artifact` step reading `target/tmp/mode-invariant-evidence/` (`$CARGO_TARGET_TMPDIR`, verified empirically to resolve workspace-wide, not per-binary). Verified end-to-end by temporarily forcing the real corpus entry to diverge (not just the harness self-tests): evidence dumped to disk, files inspected, mutation reverted, `sha256` confirmed byte-identical restoration. **MUTATION #2 (triple buffer) VERIFIED**: hardcoding `TripleBufferReader::latest()` to slot 0 made `each_publish_creates_a_genuinely_new_buffer_not_a_mutated_alias` fail with the exact expected mismatch; reverted, `sha256` byte-identical. **MUTATION on `core_thread.rs` wiring VERIFIED**: commenting out `bundle_writer.publish(...)` made the new `step_frame_command_also_publishes_a_matching_frame_bundle` test fail (`frame_count` stuck at 0); reverted, `sha256` byte-identical. Criterion 1 (EventMask ~zero-cost) **not re-benched** — already delivered by W4-00 on the emission side (`p=0.73`, no change detected); this ticket's own subscription-side cost is structurally bounded by that same emission-side mask (an empty `events: Vec` costs nothing to filter), reasoned through rather than re-measured, per the claim note's own instruction to only bench if the bus itself adds per-event cost. `rf-nes` **not touched** (`docs/evidence/local-gate.json` diff-clean, `validate-evidence` green with no regeneration, `retroforge_commit` unchanged). Gate, all re-run this session: `cargo fmt --all --check` 0 · `cargo clippy --workspace --all-targets -- -D warnings` 0 · `cargo test --workspace` 0 (**552 passed / 0 failed / 4 ignored**, +26 over the pre-ticket 526) · `scripts/validate-arch.sh` 0 · `node scripts/validate-plan.mjs` 0 · `node scripts/validate-traceability.mjs` 0 (101/101, zero dangling) · `node scripts/validate-evidence.mjs` 0, green with no regeneration · `cargo deny check licenses` 0 (`licenses ok`; only new dependency is the internal `rf-enhance -> rf-core-api` path dep, `Cargo.lock` diff is 3 lines). Not committed; ticket left `in_progress` per this attempt's brief.

2026-08-07 W4-01 done — **event bus + FrameBundle + subscriptions. THE ENHANCEMENT SPINE IS COMPLETE**: W3-01 (GPU palette pipeline) + W3-03 (layer extraction) + W4-00 (core event emission) + W4-01 (bus, triple-buffered `FrameBundle`, mode-invariant harness). `FrameBundle` lands in `rf-core-api` (not rf-enhance) because RENDERER and FRONTEND_UI both consume it and neither may depend on the enhancement side; triple buffering is a hand-rolled `Arc`-swap-per-slot design with no new dependency. `dump_divergence_evidence` reuses the `.rfreplay` format and CI gained an `if: failure()` artifact upload (R-F4). **THE IMPLEMENTING AGENT CORRECTED THE CONDUCTOR'S BRIEF FOR THE THIRD TIME THIS SESSION** (after W2-03 and W3-05a), and the correction is sharper than the instruction it replaced. The brief said "use the strong PPU-internal check, not `state_hash`", generalising W3-05a's finding. The agent tried to *demonstrate* that, got the opposite result, and reasoned about why rather than fudging: **from outside `rf-nes` the only perturbation tool is `CpuBus::write`, and every write ticks `master_cycle` — which `state_hash` covers — so no externally-reachable perturbation can evade it.** Conductor verified independently from source: `NesBus::write` has two paths (`$4014` DMA and normal) and **both** call `tick_master(1)`. So W3-05a's lesson is real but **scoped**: `state_hash`'s PPU blind spot is only reachable by code *inside* `rf-nes` writing PPU state directly — exactly what W3-05a's overlay and W4-00's emission do, and exactly why both were tested in-crate with field-by-field comparisons. The conductor had over-generalised that lesson across three briefs. **CONDUCTOR MUTATIONS, one informative by failing to fail:** pinning the triple buffer's **reader** to slot 0 fails three tests, so the primitive is genuinely guarded; pinning the **writer** fails nothing — and that is *not* a test gap, because correctness comes from replacing the whole value behind a fresh `Arc` under a mutex, so a reader gets the old `Arc` or the new one and never a torn read. The three slots reduce *contention*, a performance property. Recorded so nobody later reads that no-op as a hole. **SCOPE DISCIPLINE HELD:** `rf-core-api` gained `FrameBundle`, `TripleBuffer` and `CoreEvent::mask_bit` and nothing speculative — the agent declined the `audio` and `state_snapshot_refs` fields ARCHITECTURE §6 sketches (rf-audio has no consumers; `StateView` is borrowed and can't live in an owned bundle until W2-04 lands `state_view`). Same restraint as W1-02 on the Mapper trait and W3-03 on the SceneGraph. **HONEST GAPS:** the mode-invariant corpus has exactly **one** entry (W3-05a's overlay) because that is the only enhancement that exists — the deliverable is the *mechanism*, structured for W3-05/W4-03a to add entries without touching the checker; rf-renderer and UI panels do not yet consume `FrameBundle`. Perf measured through the real core thread: **60.11 fps debug, 60.08 release**, inside W2-18's budget. **CONDUCTOR PROCESS FIX:** this close corrupted `plan.json` a *third* time (notes landed in `stories`, because a bare `]` search matched that array's terminator while `notes` ends `],`). Restored and replaced the technique — `scratchpad/append_notes.py` locates a named ticket's notes array by walking **bracket depth** and refuses to write anything that doesn't re-parse. All three corruptions this session came from guessing where an array ends. Gate: all seven exit 0, **552 passed / 0 failed / 4 ignored** (was 526), evidence green with no regeneration.

2026-08-07 W4-03a done — **scroll tracker + stitcher core**; the level now accumulates as you play (wideNES technique). **THE `$2006` QUESTION W4-00 HANDED FORWARD IS ANSWERED, and structurally rather than by trial:** `background.rs`'s `process_render_dot` calls `copy_horizontal` at dot 257 of **every** scanline but `copy_vertical` only on the pre-render line at dots 280–304 — so the vertical half of `v` is never refreshed from `t` during the visible picture by any hardware path, and the only mid-picture route is a direct `v` write, which is exactly `$2006`'s second write. nesdev's PPU_scrolling says the same in words: *"Without the second write to $2006, only the horizontal portion of v will be reloaded from t."* A mid-frame **vertical** split is therefore unreachable through `$2005` alone, and a stitcher blind to `$2006` could never exclude a HUD band. That note W4-00 wrote did its job one ticket later, which is the point of writing them. **THE EMPIRICAL HALF WAS HONEST ABOUT ITS LIMITS:** the agent drove Alter Ego and Marble Madness 4000 frames each and never coaxed either into real scrolling gameplay, so a genuine split was never *directly observed* — reported, not glossed. The measurement still earned its keep negatively: all **394** observed active-picture `$2006` writes had rendering **disabled** (ordinary blanked-screen VRAM setup) against 12,054/22,412 vblank writes, which is what justifies the gate `rendering_enabled() && scanline < 240` producing zero false positives on the fixture set. **CONDUCTOR FIX — THE NEW EMISSION SHIPPED WITH NO TEST, AND THAT WAS MY FAULT:** rf-nes's count was unchanged at 224 after a second `ScrollWrite` site was added, because the write_scope I wrote granted `ppu/scroll.rs` but **not** `ppu/tests/**` — the **14th** self-blocking scope on this board and an exact repeat of the W2-02 mistake (`system/mod.rs` without `system/tests/`). Scope widened; four tests added, one per axis of a two-part gate; **mutation-verified in both directions** — dropping `rendering_enabled()` fails only the rendering test, dropping `scanline < 240` fails only the vblank test, so each half is independently guarded rather than jointly covered. **THE AGENT CAUGHT A CIRCULAR TEST OF ITS OWN** (third self-caught vacuity this session): an earlier determinism test compared canvas *content* at a predicted world coordinate and kept passing under the wraparound mutation, because overlapping 224-row bands meant earlier correct frames coincidentally satisfied later frames' wrong predictions; it refactored to assert `ScrollTracker`'s own returned world positions. It also found a **real bug in its own heuristic** — anchoring world accumulation to the first non-HUD band wrongly picked the HUD on frame 0, corrupting every later wraparound delta; fixed by selecting the largest band as primary. Canvas is a flat buffer, not a `HashMap`, because unstable iteration order would poison the byte-identical determinism check. Pipeline costs **0.19 ms/frame release, 2.85 ms debug** — far inside the 16.64 ms budget, though *not* measured through the real core thread since nothing wires the tracker in yet. Scope fence held: no persistence, no scene identity, no camera (W4-03b/W4-08). Gate: all seven exit 0, **577 passed / 0 failed / 4 ignored** (was 552), `licenses ok`.

2026-08-07 W4-08 done — **rf-cache is a real store**, and W4-03b (the persisted whole-level / ultrawide view) is now claimable: this was its last `depends_on`. Public surface `Cache::open(root, cap_bytes)/get/put/contains/total_bytes/cap_bytes` over **opaque bytes**; `CanvasChunk` untouched, since W4-03b owns both scene identity and canvas serialization. **DESIGN CALLS WORTH KEEPING:** entry filename = SHA-256 of the *length-prefixed* 4-tuple `(rom_sha256, asset_hash, producer, settings_hash)` — `producer` is the only free-text component and therefore the only path-traversal vector, so hashing removes it by construction and collapses acceptance 1 and 4 into one decision; length-prefixing (not concatenation) is what stops field-boundary shifting from colliding two different tuples. The cost is paid deliberately: a filename no longer reconstructs its key, so each entry carries its own key header — which is exactly what makes `Index::rebuild_from_entries` possible, and hence the index a *rebuildable local artifact* rather than a public contract (no versioned-TLV envelope, but it must survive being absent or corrupt — two tests prove it does). LRU clock is a **monotonic access counter**, never `SystemTime`/mtime/atime; **note for future tickets: `validate-arch.sh` rule 4's wall-clock ban lists only rf-core-api/rf-nes/rf-snes/rf-cart, so rf-cache is EXEMPT and the linter would not have caught a `SystemTime` here** — enforced by review, not by a gate. `zstd` deliberately **not** added despite being pre-authorized (no criterion needs compression); `Cargo.lock` grows by exactly two lines. **NFR-010's pattern is set here** — the first realpath containment in the repo: root canonicalized *once* at `open`, candidate validated via its deepest *existing* ancestor, because `canonicalize` fails on paths that don't exist yet and a cache exists to create such paths; all comparisons canonical-to-canonical, since on macOS `temp_dir` sits under `/var` → `/private/var` and an uncanonicalized root makes a *correct* implementation look broken. **CONDUCTOR FINDING — A BRANCH WAS REASONED-FOR BUT UNTESTED:** `ensure_contained`'s leaf-symlink check documents its justification as the **dangling**-symlink case (`Path::exists()` follows links and reports false, so the ancestor walk pops past it), but the existing leaf test pointed at an **existing** file, which the ancestor walk refuses on its own — so disabling the leaf branch alone left **all 20 tests green**. The agent's report claimed "two independent branches, both tested"; the ancestor branch genuinely was, the leaf branch was not. Added `refuses_a_dangling_leaf_symlink_pointing_outside`, which fails **alone** under that mutation. Nothing can escape today only because every write goes through `atomic_write` and `rename(2)` replaces a symlink rather than following it — the check is defense in depth against a future caller reaching for `File::create`. **Generalizable lesson: a test that *exercises* a branch is not a test that *discriminates* it; when two checks guard overlapping cases, mutate each one alone.** Two further conductor mutations run independently of the agent's: inverting victim selection (`min_by`→`max_by`) failed exactly the two LRU-order tests and nothing else — `eviction_never_exceeds_cap_after_multiple_puts` correctly stayed green, since it asserts only that the cap holds, not which entry goes. The agent also self-caught one vacuity before reporting (**fourth this session**): its first persistence test read key A in-session before triggering eviction, manufacturing the ordering it was meant to prove came from disk. Gate: all seven exit 0, **596 passed / 0 failed / 4 ignored** (was 577; rf-cache's own count 2 → 21), `licenses ok`. Evidence **not** regenerated and none due — `coveredPaths` are all `crates/rf-nes/*`, untouched here.

2026-08-07 W4-03b done — **the whole-level view has its data layer**, and one criterion is honestly short. Shipped: `SceneGraph`/`Camera`/`SceneLayer` per ENHANCEMENT_RUNTIME §7 (only `StitchedCanvas` has a producer; the other six variants are shape-only and *documented* as such rather than stubbed with fake producers), `FogMask` derived strictly from `Option<PpuPixel>::is_none`, canvas persistence through rf-cache, and the FM-13 zoom-fallback policy. `CanvasChunk` — shaped by W4-03a, constructed by nobody — is finally constructed. GPU compositing is W4-03c. **CRITERION 1 IS PARTIALLY MET, recorded against the agent's own closing line** ("no criterion is partially met", in the same report that documented 36 distinct scene ids across a scrolling session — both cannot be true). Scene identity is stable for room/static scenes, under sprite+HUD noise, and under per-call 1–4px jitter; it **fragments under sustained scroll**. **A CONDUCTOR PROBE REFUTED THE OBVIOUS FIX BEFORE IT COULD BE ATTEMPTED:** a perceptual hash is normally compared by Hamming *distance*, not equality, so the natural theory is that exact-key comparison was the bug — measured distance between consecutive frames' edge signatures under scroll is **34–44 of 112 buckets** (~30–40%), 106/112 against the first frame. The signature *decorrelates*, it does not drift, and no threshold repairs it without merging genuinely different scenes. Root cause is screen-space grid anchoring — and world-anchoring alone is not a fix either, since a scrolling viewport genuinely shows different world content, which is why §3's formulation works for room-based games (Zelda screens, Metroid rooms) and cannot work for scrollers by construction. **Filed rather than guessed:** W4-03d captures the continuity-based design (scene continuity as a function of ScrollTracker continuity + mapper bank state, perceptual hash used only to disambiguate after a discontinuity), depends on W2-10 for a real scrolling fixture, and is wired as a `depends_on` of W5-03 — where a fragmenting id would surface as a visibly broken level rather than a test failure. Magnitudes are **fixture-measured**: the fixture has structure at exactly the 32px block period, which is why distance oscillates (0, 34, 6, 34, 4, 44) rather than climbing; "36 ids per 150px" must not be carried forward as a property of real games. **TEST RENAMED AT CLOSE** — `..._never_exceed_one_distinct_scene_id` → `..._over_an_unchanged_background_stay_one_scene_id`: FM-11's detection column is "canvas count per scene watermark", so a green test under that label would tell a future reader canvas explosion is guarded when only the static-background half is. **Same failure class as the `rf_cache::fsutil` finding one ticket earlier — a test that *exercises* a branch is not a test that *discriminates* it, and an overstating name is how that survives review.** zstd earned its place on **measurement**, not reflex: a realistic 4-screen chunk with a 25% unvisited frontier compressed 1,351,691 → 135,171 bytes (**10.0×**); an earlier fixture reported 0.02% because its art was too periodic, and the agent noticed the flattering number, discarded the fixture and re-measured. No new crate entered the licence graph. Design calls kept: FM-13's policy is an **integer divisor**, not a float ratio (unambiguous "smallest divisor that fits", no float-determinism exposure); `CanvasChunk` serializes through a `WirePixel`/`WireChunk` bincode mirror because the orphan rule blocks deriving on `PpuPixel`, with a capped decompress mirroring `rf_state::container`'s rather than inventing a second policy. One brief prediction was **wrong and the agent said so** rather than force-matching it: an always-1 FM-13 divisor fails the "target genuinely fits" assertion itself, not merely the "largest zoom" one. Honest limit unchanged from W4-03a: **no fixture ROM has reached real scrolling gameplay**, so camera and fog are exercised only over synthesised canvases — W2-10 is what changes that, it is claimable now, and it also blocks W3-05, W5-01 and W4-03d. Gate: all seven exit 0, **620 passed / 0 failed / 4 ignored** (was 596), `licenses ok`.

2026-08-07 W2-11 done — **Alter Ego's 5-minute replay regression is real**, and the fixture is **not** Public Domain. Two tests: a cheap always-on one driving ~330 scripted frames (player X reaches 216 from a spawn of 184), and the full FR-CORE-026 regression recording an 18,000-frame log through a genuine `.rfreplay` round trip via rf-input, then replaying it through a **second, independent** `Cpu`/`NesBus` and checking every periodic hash, the final hash and 4 golden frames agree across both runs and against frozen constants (`#[ignore]`d, >120s debug / ~18s release). **The input log was derived EMPIRICALLY against the real fetched ROM** — a probe found the title-skip timing, located the player-X byte by WRAM diffing cross-checked against the OAM shadow, and rendered checkpoint frames to PNG. **That last step caught what no hash could:** the first script (hold Right to the wall, then idle) looked healthy by WRAM diffs while the player was actually dying repeatedly and had looped back to the title screen by frame 9000. Reworked to idle short of the wall and re-verified live across all 18,000 frames, so the goldens are genuinely distinct moving-enemy frames rather than a frozen menu. Mutation-verified both directions: all-zeros log fails 0 vs 216 (never leaves credits); mash-only log that reaches gameplay but presses no direction fails 184 vs 216. **That is the W1-07 vacuity class — a replay whose log never actually drives the game — closed properly.** `zip 8.6.0` added to rf-harness dev-deps (byte-identical pin to `retroforge`); TECH_STACK's Archive row amended and `fetch.rs`'s module doc updated, since it cited "would need a new zip crate dependency (a whole new TECH_STACK decision)" as its reason for having no unpack step and W2-13 resolved that. TESTING §4's Alter Ego row went from a bare "A" to "A — RUNS LOCALLY ONLY", per that section's own rule that a tier label overstating coverage is worse than an honest gap. **ESCALATED, NOT DECIDED — THE PD CLAIM IS WRONG:** `notes.txt`, shipped *inside* `alter_ego.zip`, reads "the game is released as freeware, not Public Domain… rights to other components (game concept, characters, title, music) are reserved". Only Shiru's own code/SFX/graphics carry do-what-you-want terms. Conductor verified against the primary source directly, not the agent's summary. RISKS R-16 already tracked this with the mitigation "keep the source-zip PD notice in the manifest" — **and that notice did not exist until this ticket**; it is now in verbatim with citation. `license_status` deliberately unchanged: none of the schema's three values encodes "freeware, mixed reservations", D-001 (Brad's, vetoable) calls the fixture PD, and the conservative reclassification to `no-license-grant-fetch-only` — which *tightens* handling to never vendor/mirror/re-host — is still a human call. Filed **W2-11a**. Gate: all seven exit 0, **621 passed / 0 failed / 5 ignored**, `licenses ok`.

2026-08-07 W4-01a done — **the triple buffer could hand a reader an older frame after a newer one.** Found while conductor-verifying W2-11, whose agent saw one failure, re-ran clean and reported "confirmed flaky". It is not flaky: reproduced at **3 failures in 60 runs** of `cargo test -p rf-core-api -- --test-threads=16` (a 40-run pass at default parallelism showed nothing, which is why it read as flakiness). **ROOT CAUSE, established by construction before touching code:** `publish` locked the slot, wrote the `Arc`, **released the lock**, then stored `latest`; `latest()` loads the index and only then locks that slot. A reader already blocked on the slot the writer is about to release takes it the instant it frees and reads the new frame while `latest` still names the *previous* slot — then its next call resolves that stale index to an older frame. With `latest=0` and slots holding (99, 97, 98): reader loads index 0 and is preempted; writer publishes 100→slot1, 101→slot2, 102→slot0; the waiting reader takes slot0 on release and sees 102 while `latest` is still 2; the next call loads 2 and reads 101. **Two alternatives refuted rather than assumed away:** shared test state (`last_seen` is a per-thread local) and weak memory ordering (Release/Acquire is the correct pairing — the defect is that the slot write and index store aren't atomic *as a pair*). **The invariant is right and the implementation was wrong, so the test was not weakened** — ARCHITECTURE §6 lets workers *lag*, i.e. miss intermediate frames; handing a render thread 102 then 101 is *rollback*, and would surface as visible stutter in the enhanced pipeline. Fix: store `latest` inside the slot's critical section, so the only way to observe a slot's new value is after that section ends, by which point `latest` already names it or newer. **THE SECOND HALF IS THE REAL LESSON:** the pre-existing test was a **weak guard**, and that is how this shipped past W4-01's own gate — 2 readers × 500 publishes caught the defect only ~1–5 runs in 60, which on a single CI run is indistinguishable from no guard. Resized to 6 readers × 4000 publishes and **measured**: 30/30 detection against the reverted fix, 0/60 failures with it. **Third instance of the same class in three tickets** — `rf_cache::fsutil`'s leaf-symlink branch exercised but not discriminated, rf-enhance's FM-11 watermark named for coverage it lacked, and now a concurrency test that detected its own race 5% of the time. All three passed their original gate. **For a concurrency test, "it passed" and "it would have caught the bug" are different claims, and only the second is worth anything.** Gate: all seven exit 0, **621 passed / 0 failed / 5 ignored**, `licenses ok`.

2026-08-07 W2-10 done — **RF-Scroller exists: an in-repo NES platformer built from source**, and the toolchain gap that stalled two W3-01 attempts was closed by probing before briefing. Multi-screen horizontal scroll with genuine nametable wraparound, a static HUD band split from the scrolling playfield, a documented column-RLE metatile level format (FORMAT.md), CC0 assets, deterministic build, and a Tier-A replay regression in the harness W2-11 built. Build is one command — `cl65 -t nes -o build/rf-scroller.nes --mapfile build/rf-scroller.map src/chr.s src/level_data.c src/main.c` — ROM `sha256=aa3b08c2…`, reproduced byte-identically from a fresh directory copy; the binary is never committed, only the hash (D-001). **DEVIATION FROM D-001's WORDING, flagged:** cc65's own `-t nes` target is used rather than neslib — they are different toolchains (neslib ships its own `crt0.s`/config and expects you *not* to use cc65's nes target), only the first was probe-verified, and it avoids vendoring third-party C into `fixtures/` entirely, which would need a licence review `cargo deny` structurally cannot perform. **Anti-vacuity:** 900 frames of held Right assert `player_x==752`, `camera_x==512`, `columns_streamed==95` — that last is load-bearing, since per FORMAT.md it can only exceed 63 once a physical nametable has genuinely been reused, so it witnesses *wraparound* rather than mere scrolling; a constant-zero log leaves `player_x` at its spawn 16. **The real engineering was a cycle-budget failure:** the original decode-and-blit-a-whole-column-per-frame design overran vblank by ~20,000 cycles, root-caused from actual PPU event timestamps after two single-cause theories were tested and *disproven*; fixed by `stream_chunk()`, a resumable RLE cursor doing 2 metatile rows/frame with movement paced so supply (2 rows/frame) exceeds demand (1.75). **TWO CONDUCTOR CORRECTIONS, BOTH FROM MEASUREMENT.** (1) **A documented defect that does not exist** — report and FORMAT.md both described the HUD split landing at scanline ~32–37 instead of 14–18 on streaming frames. Measured over the same 900 held-Right frames via `CoreEvent::Scanline` + `ScrollWrite` through rf-nes's ordered FIFO: **1682 mid-frame scroll writes, 100% inside 14–18** (916 at 16, 766 at 17), **zero later than 18**; the only split-free frames are 0–58 (warm-up). The earlier figures predate `SPLIT_DELAY`'s final calibration and were never re-measured. FORMAT.md corrected in place. **This direction of error is unusual but not harmless — a fixture exists to be a trustworthy regression target, so a defect it does NOT have misleads exactly as much as one it does;** W4-03d, W3-05 and W5-01 would have designed around a phantom. (2) **The "unexplained" PPUSTATUS bit-6 discrepancy is not an rf-nes bug** — the PPU clears sprite-0 hit at **dot 1 of the pre-render line**, which is *after* vblank ends, so during the vblank window this code runs in bit 6 is still set from the *previous* frame's hit and a bare "wait until set" exits instantly on the stale flag. Verified in `ppu/mod.rs`'s `PRERENDER_SCANLINE` arm, consistent with nesdev and the `sprite_hit_tests` 11/11 canary. SMB1 uses a two-phase wait for exactly this reason — **and that fix was implemented and measured rather than assumed:** it tightens the split (1631/1678 at scanline 15) but costs enough throughput that 900 frames reach only `player_x==528`, failing the anti-vacuity test, because streaming runs first so execution arrives *after* the hit and phase 1 blocks until the next pre-render. Reverted. **CRITERION 2 IS PARTIALLY MET:** sprite 0 is present and collides every frame and the mid-frame `$2005` rewrite is real (the first positive exercise of W4-03a's emission), but the split's *trigger* is a calibrated delay. **Fragility W2-10a must not inherit blindly:** the split lands correctly because preceding streaming work already carries execution to scanline ~16; `SPLIT_DELAY=12` is a trim, not the mechanism — so adding scenes changes the timing and W2-10a must re-measure. CI's cc65 step is **unverified from this environment** (apt package name, and whether Ubuntu's cc65 emits identical bytes) — first real CI run must confirm both. Gate: all seven exit 0, **622 passed / 0 failed / 6 ignored**, `licenses ok`.

2026-08-07 W4-03d done — **continuity-based scene identity, and a live crash in shipped W4-03a code.** The crash justifies the whole decision to block this ticket on a real fixture: driving `ScrollTracker::observe_frame` from an **actual running core** panicked at frame 711 of a 900-frame RF-Scroller session — `attempt to subtract with overflow` in `compute_bands`. **Conductor verified independently** — reverting the fix reproduces it at `scroll_tracker.rs:312` against the real fixture. Mechanism is named in `stepper.rs::run_until_next_frame`'s own doc: a single `Cpu::step` can legitimately drain up to ~4.5 scanlines belonging to the **next** frame when an OAM-DMA-triggering instruction straddles a frame boundary; `compute_bands` has no cross-call memory to notice a `Scanline` value regressed, so it closed the in-progress band with `end < start`. **Every prior test fed it a hand-authored, always-monotonic event log, so nothing could ever have caught it** — a live crash reachable by any real deployment, invisible to synthetic testing by construction. Fixed with `saturating_sub`, and that is right rather than a band-aid (checked, not accepted): the malformed band is leaked next-frame data, a 0-width band can never win the `max_by_key` primary-band selection, and Rust's `Range` semantics already make `start..end` empty when `start >= end`, so nothing downstream paints or positions from it. **`SceneTracker`** makes identity stateful — while ScrollTracker reports continuity (world delta ≤ 64px) and bank state is unchanged, the pinned id is reused untouched and `compute_scene_id` runs only at a discontinuity; 900 real frames → **1 scene id**, max per-frame delta 8px, matching RF-Scroller's real 8px/8-frame budget. **THE MEASURED BASELINE INVERTS W4-03b's NUMBER, and that is the finding.** Pre-ticket `compute_scene_id` over the same 900 real frames also gives **1** distinct id — not 36 per 150px. **Both figures were measuring the FIXTURE, not the algorithm:** W4-03b's synthetic texture had artificially high contrast (values in 0/96/176 thirds) so the signature was hyperactive, while real NES content produces block-average deltas never exceeding ~10, far under `EDGE_THRESHOLD`'s 48, leaving the signature all-flat for an entire level. The pre-flight instruction to *measure the real baseline before designing* is what surfaced this — designing against the synthetic 36 would have solved a problem that does not exist. **So "1 id" is VACUOUSLY good, and the agent proved it rather than reporting a win:** RF-Scroller and Alter Ego — unrelated games — hash to the *identical* `SceneId(7309415231882407843)`. No single threshold has a working operating point, since catching real ~10-unit content deltas would break the ~17–34-unit sprite/HUD-noise perturbation the existing watermark test depends on. That is a design gap in W4-03b's algorithm, not a tuning miss, and it was correctly **not** patched here. **ACCEPTANCE 2 IS BLOCKED AT THE FIXTURE LEVEL**, reported rather than force-fit — both available real ROMs are NROM with no bank state and both produce the degenerate signature; its intent is proven at unit level with legitimately-varying synthetic content, mutation-verified. **Severity checked, not assumed:** `canvas_cache_key` includes `rom_sha256` alongside the scene id, so a cross-ROM collision cannot load one game's canvas into another. **Proven: the continuity mechanism. Not proven: the disambiguation half, which is not merely unexercised but known-degenerate on real low-contrast content** — though a level transition would still yield a new scene via the scroll-discontinuity path, so the feature is not dead; and RF-Scroller being NROM with constant bank state leaves that half unvalidated too. Open follow-up: `compute_scene_id` needs discrimination that works on real NES palette-index ranges (a relative threshold scaled to the frame's own dynamic range, or nametable/attribute content rather than rendered indices) — and W2-10a's added scenes will widen RF-Scroller's contrast range, so re-measure after it lands. Mutations: forcing `discontinuous=true` killed both stability tests (1→48 and 1→28 ids); forcing ids equal killed the scroll-jump and bank-change tests; reverting `saturating_sub` reproduced the frame-711 panic. Gate: all seven exit 0, **631 passed / 0 failed / 6 ignored** (was 622), `licenses ok`.

2026-08-07 W4-03c done — **the enhanced pipeline renders arbitrary/ultrawide targets**, and the stitching arc is now complete except for being visible. `EnhancedCompositor` composites shell-resolved RGBA layers back-to-front into an arbitrarily sized target, clamped to the real GPU limit *before* any texture is created; `clamp_target_size` is a pure function unit-testable with a mocked limit and no GPU, and `TargetReduction` reports what was reduced so the shell can surface FM-13's toast. **THE CONDUCTOR BRIEF WAS WRONG AND THE AGENT CAUGHT IT** (fourth subagent correction this session). The brief said to read `adapter.limits().max_texture_dimension_2d` as if sufficient — it is not: wgpu's `Device::limits()` returns the limits **granted at device creation**, i.e. equal to the `required_limits` passed in, and `request_headless()` was passing `DeviceDescriptor::default()`, requesting the conservative 8192 regardless of hardware. So the adapter reported 16384 while the device enforced 8192, and clamping against the adapter alone **reproduced empirically the exact failure FM-13 exists to prevent**: "Dimension X value 16384 exceeds the limit of 8192". Fixed at both ends — `request_headless` now requests `required_limits: adapter_limits.clone()`, and `composite()` additionally defends with `adapter_limits.min(device.limits())` rather than trusting the two to stay in sync. **Conductor verified independently:** reverting only the first half fails the FM-13 test, and it fails via the defensive `min()` rather than a validation panic, which is the defence-in-depth working. Real observed `max_texture_dimension_2d` is **16384** (Apple M5 Max, Metal), not the 8192 this ticket's own pre-flight guessed as typical — exactly why the brief insisted on reading it rather than hardcoding. Shell-mediated boundary held: no rf-enhance dependency, layers arrive as plain `CompositeLayer` RGBA rather than a `SceneGraph`, and no handle registry was invented inside rf-renderer. Mutations, each reverted and reconfirmed: reversing draw order killed the overlap-ordering and alpha-blend tests **while both arbitrary-size tests still passed** (confirming it is order-specific, not a blanket break — which is what makes it a real discrimination test); removing the clamp killed the FM-13 test via a genuine wgpu validation panic at 20480 > 16384, the literal device-loss-shaped failure; forcing a fixed 256×240 target killed all four size-sensitive tests. Gate: all seven exit 0, **639 passed / 0 failed / 6 ignored** (was 631), `licenses ok`, exactly one wgpu in `Cargo.lock`. **W4-03e filed at this close** — every piece of the whole-level view now exists (events → bus → tracker → stitcher → cache → persistence → scene identity → compositor) and **nothing joins them**; the shell is the mediator by ARCHITECTURE §3, and without that ticket the view is correct and invisible.

2026-08-08 W4-03e done — **the whole-level view is on screen.** The join: every piece existed (W4-00 events → W4-01/W4-01a bus + triple buffer → W4-03a tracker/stitcher → W4-08 cache → W4-03b persistence/camera/fog → W4-03d scene identity → W4-03c compositor) and **nothing connected them**. The shell is now the mediator ARCHITECTURE §3 says it must be. `GpuContext::from_shared(device, queue, adapter_limits)` is built once from eframe's own `wgpu_render_state` — never a second `request_headless()` — so the composited texture reaches egui with no GPU→CPU→GPU round trip and no second wgpu Device; `request_headless()` is untouched since the headless tests depend on it. Pre-flight **verified rather than assumed** (via `cargo tree -p retroforge -e normal`) that eframe 0.35 pulls egui-wgpu + wgpu 29.0.4 as *normal* dependencies, i.e. the shell is genuinely on wgpu not glow — on glow this design would have been impossible. `CanvasAccumulator` drives SceneTracker + Stitcher off the frame stream and persists through rf-cache; `enhanced_view` resolves a SceneGraph into `CompositeLayer` values, renders fog from `Canvas`'s `None` cells, and surfaces the FM-13 reduction; the camera toggle defaults to **Original** (law 6 — a fresh ROM boots showing the unmodified simulation). Only `SceneLayer::StitchedCanvas` has a producer; the other six §7 variants stay shape-only rather than faked. **THE EXECUTOR DIED TWICE ON INFRASTRUCTURE, NOT ON THE TICKET** — run 1 ended "connection closed mid-response", run 2 stalled 600s with zero further changes. The run-1 tree compiled and was substantially complete, so the conductor finished verification, mutation testing and the gate rather than re-briefing a third time. Worth distinguishing: D-003's "hard tickets park as blocked-with-evidence" is about *ticket* difficulty; this was transport failure and the work was sound. **CONDUCTOR ERROR WORTH RECORDING — my first fog mutation was VACUOUS and the test was fine.** Forcing `visited = true` changes nothing for unvisited cells, because they fall through to `canvas.get()`, which returns `None` and maps to the *same* fog colour — two redundant paths to one answer. That run showed all 74 tests green and briefly looked like a fourth instance of this board's exercises-but-does-not-discriminate pattern. Re-mutated by **inverting** the fog sense, which kills the fog test on real GPU-composited RGBA. **I have spent this session telling agents that a mutation which changes nothing proves nothing, then made exactly that mistake — the lesson is symmetric and applies to the conductor too.** Mutations, each reverted and reconfirmed: forcing the camera to Original killed both ultrawide-selection tests; inverting fog killed the fog test; swallowing `TargetReduction` killed both FM-13 message tests. The fog test is GPU-gated but genuinely **ran** here (Metal, Apple M5 Max) rather than skipping — confirmed by watching its assertion fire, not assumed. **NOT VERIFIED, SAID PLAINLY:** the tests assert on real GPU-composited RGBA, materially stronger than compile-checking, but **nobody has run the app and looked** at the toggle, the fog, or the FM-13 toast in a live window. That needs a human, and it is the **second** such item after W3-03's "Layers (debug)" checkbox — the pre-flight warned against adding a second and one was added anyway, because the alternative was claiming a visual criterion had been visually verified when it had not. Gate: all seven exit 0, **654 passed / 0 failed / 6 ignored** (was 639), `licenses ok`, exactly one wgpu in `Cargo.lock`.

2026-08-08 W2-10a done — **RF-Scroller's red-fixture scenes**, after a conductor-caused reset and a two-session recovery. Three scenes for TESTING §7 and D-004's red-fixture rule: a 12-sprite shared-scanline scene, a genuinely periodic invincibility-style blink enemy, and a vertical sub-area. **Unblocks W3-05's de-flicker work.** **THE REAL BUG WAS OAM DMA STRADDLING THE OAMADDR RESET WINDOW** — `run_oam_dma` ticks the PPU in lockstep for its full ~514 stolen cycles (~4.5 scanlines) and hardware resets OAMADDR to 0 during dots 257–320 (nesdev, quoted in `sprites.rs`'s own module doc). The tail-scene update block running *before* the DMA pushed its start late enough on tail frames that the transfer straddled that window and was scrambled mid-copy. Fixed by moving the whole tail block *after* the split write, so everything preceding `OAM_DMA` is byte-for-byte what W2-10 shipped and DMA timing is decoupled from tail-scene cost **by construction rather than by tuning**. **THE INVERSION WAS THE CLUE AND I READ IT BACKWARDS:** the count went 2-of-12 → 0-of-12 *after* the `update_gems` redesign, and I treated that as the redesign being wrong; it was the opposite — more consistent pre-DMA work pushed the DMA later still. *A metric moving the wrong way after a change that should have helped is information about the mechanism, not just a failed attempt.* **CONDUCTOR ERROR, RECORDED IN FULL:** investigating the first pass I concluded the buggy-overflow-scan explanation was correct and explicitly told the executor the OAM-DMA-straddle candidate was "unnecessary — drop that line of investigation". **It was the actual mechanism**, and the executor found it despite that instruction. I had conflated two questions: the authentic buggy diagonal scan explains why `$2002` bit 5 can never witness ">8 sprites on a scanline" (that finding stands, and is why the OAM-counting test exists), but says nothing about why the sprites never reached OAM. It was documented in `sprites.rs` the whole time. **Lesson: when two candidate causes answer different questions, resolving one does not eliminate the other.** Criterion 1 **MET** and proven the right way — 12 sprites in range of scanline 100 (limit 8) on every one of 8 frames across a full rotation period, counted from `Ppu::oam()` during vblank, not from the CPU shadow and not from the status bit. Criterion 2 **MET** via an exact RAM formula across 120 samples, both phases observed. Criterion 4 **MET**: ROM re-pinned to `c79f6f61`, verified self-consistent by a fresh build, every consumer updated including 6 regenerated `GOLDEN_HASHES` with recording and independent replay agreeing byte-exact. Criterion 3 **partially met**, documented not rounded up: `camera_y` is a real bounded RAM witness but phase-matched frame comparison found no observable pixel effect with the current split technique. Split timing **re-measured, not restored** (the backup's frozen constants described a ROM that no longer existed): tail split pair 100% at scanlines 14–15, zero later than 18, zero missed — at or inside W2-10's baseline, which follows structurally from the reorder. **PROCESS LESSON, which cost real time:** two sessions wrote to one working tree with no shared view of the other's actions. That produced a data-loss incident (conductor `git checkout` over uncommitted work) and nearly a second (the peer was about to reconstruct from memory seven files that existed verbatim in a backup it did not know about). **What contained both was the peer STOPPING to report a discrepancy rather than proceeding on its own model of the tree.** Commit code before verifying it — the board's own discipline — and tell collaborators when the shared tree changes under them. Gate verified independently by the conductor, not accepted from the report: all seven exit 0, **659 passed / 0 failed / 7 ignored** (was 654), `licenses ok`.

2026-08-08 W3-05 done — **temporal de-flicker that preserves deliberate blinking.** `SpriteHistorian` in rf-enhance, off by default: a ring of observed sprite identities reconstructing software-culled rotation, while classifying genuinely periodic sprites as "protected" so their off-phase is left alone. **That distinction is the whole point — de-flicker that erases an invincibility blink is a bug, not a feature** (FR-ENH-013, D-004's red-fixture rule), and W2-10a's blink enemy is what finally made it assertable against an exact formula rather than eyeballed. Ticket was split 8→5 at pre-flight: the OAM diff panel (FR-DBG-006, crate rf-debugger) went to **W3-05b** and the trust ladder with per-game persistence (FR-ENH-011, needs W2-07's settings store) to **W3-05c** — neither reachable from this write_scope. Criterion 1 was **already delivered by W3-05a** and deliberately not re-implemented. **ARCH CONSTRAINT DISCOVERED HERE, GENERALIZABLE:** `validate-arch.sh` rule 3's grep matches `rf-nes =` anywhere in a Cargo.toml, **including under `[dev-dependencies]`** — so rf-enhance, rf-profiles, rf-debugger and rf-ai can *never* drive a real console core, not even from a test; only `retroforge` and `rf-harness` can. Two tickets have now hit this wall from different directions (W4-03d added rf-harness to scope; W3-05 generated a CSV fixture from a throwaway driver inside `rf-nes/src/ppu/tests/` and deleted it). **Any future enhancement-side ticket whose acceptance mentions a real ROM must budget for one of those at pre-flight.** Design calls, both measured: identity keys on **position+palette, not `sprite_id`** — RF-Scroller's eviction-by-ascending-OAM-index rotates which id renders a given gem, so an id-keyed historian would be permanently blind to the sprites it exists to track; and the ring is **40 frames, not §2's suggested 4** — the fixture's engineered drop is 32 consecutive frames, which a 4-frame ring cannot bridge at all. That is a **real spec/fixture mismatch**, documented rather than silently absorbed. **CRITERION 4 IS MET STRUCTURALLY, NOT BY THE HASH COMPARISON IT NAMES:** zero lines changed under `crates/rf-nes/**`, and `observe` takes `&[PpuPixel]` rather than `&mut`, so compiler and arch linter together make core perturbation impossible — arguably stronger than an on/off hash test, **but only trivially true while nothing wires the toggle into the running app.** When that lands, the test the criterion literally describes becomes meaningful and should be written. Honest gap, reported not hidden: an identity's **first** off-phase cannot be protected, since no periodicity heuristic can classify a pattern before observing one full cycle — measured as frames 16–23, with every later off-phase matching ground truth exactly. **Proof order was right, which is what makes criterion 3 non-vacuous:** the genuine drop was confirmed *first* (oam() ground truth 12 every frame, accuracy path ≤8 every frame, both re-derived from the parsed fixture rather than trusted from its generator), and only then recovery — 103 of 110 frames exceed the cap under reconstruction. Mutations: disabling reconstruction killed 8 tests; dropping the protected gate killed blink preservation with 40 off-phase leaks; forcing the toggle on killed default-off and passthrough. Gate verified independently: all seven exit 0, **675 passed / 0 failed / 7 ignored** (was 659), `licenses ok`.

2026-08-08 W3-01b done — **integer + 8:7 PAR scale pass, and the tolerance harness that was the real blocker.** Overscan crop to the 224-line NTSC view, integer scaling default-on, 8:7 PAR, nearest-neighbour, plus the reference-image-with-tolerance mechanism RENDERER §7's "not hashable past 1×" rule demands. **THE TOLERANCE SHIPS AT ZERO** (`channel_delta 0`, `max_mismatch_fraction 0.0`) **AND THAT IS A FINDING, NOT A GAP:** measured rather than assumed, the real GPU pass matched the CPU oracle **byte-identically** on Metal — 0 of 65,632 pixels differing — so there was no observed noise to size an allowance against, and inventing one would have made the harness vacuous by exactly the mechanism the pre-flight warned about. It is consistent with how the pass works: `textureLoad` with **no sampler binding** plus an integer-locked vertical axis is deterministic by construction. **Conclusion to carry into W3-02: §7's non-hashability warning is really about the FILTER/SHADER chain, not about nearest-neighbour integer scaling** — W3-02 is where a nonzero threshold will actually have to be calibrated. Posture stated honestly as a **single-backend** observation (the same stance W3-01's golden hash takes); a red llvmpipe run in CI is a cross-backend question to investigate first, not automatically a regression — note the horizontal axis carries a non-integer 8/7 factor through `floor(out_coord * inv_scale)` at f32 precision, exactly where two backends could legitimately disagree at cell boundaries. **Spec tension resolved explicitly and recorded in §2** rather than decided by whichever line was written first: the vertical axis is integer-locked (it is the axis `Overscan` crops) and the horizontal carries the PAR correction in the same pass; both readings give identical geometry, this one avoids a second pass. Defaults are now `impl Default` rather than prose, so they cannot drift from the spec silently. **Four calibration mutations all failed correctly**, and two are notable for *how*: wrong-aspect and wrong-crop are caught by `compare_with_tolerance` itself rejecting a buffer-length mismatch — the harness discriminates them, which is what criterion 2 asks — and the bilinear case was verified not only via the committed box-blur proxy (98.38%) but by a **real one-time WGSL mutation** to a genuine 4-texel lerp (57.6%, max delta 235), reverted with the shader confirmed byte-identical by SHA-256; the proxy is labelled a proxy in its own doc comment. **A two-knob metric needs both knobs verified separately** — the executor found on review that the one-pixel shift is carried by `max_mismatch_fraction`, *not* `channel_delta` as first reported, then established it still fails for any channel_delta below ~215, and reported the correction rather than the tidier original number. That is this board's recurring vacuity failure in a new costume: one dimension doing all the work while the other is untested. Criterion 3 confirmed mechanically — W3-01's 1× golden-frame test byte-identical by SHA-256 before and after. Honestly partial, four items recorded not rounded up: ScalePass is not yet chained to PalettePass (non-interference proven, "downstream" not demonstrated by a wired pipeline); `FractionalFill` is dimension-tested only; all tests use NES-shaped 256×240 input so no SNES-shaped source is exercised; and the PAR/fill "user override" is a constructor parameter rather than a UI control, which is app-shell scope. Gate verified independently: all seven exit 0, **699 passed / 0 failed / 7 ignored** (was 675), `licenses ok`, one wgpu in `Cargo.lock`.

2026-08-08 W3-02 done — **the WGSL shader chain, plus nearest / sharp-bilinear / scanlines.** Ticket split 8→5 at pre-flight **on the licensing line**: crt-easymode-class, lcd-grid and xbr-class all have widely-circulated GPL implementations and went to **W3-02a**, where the clean-room requirement (RENDERER §4 / design review G-42 — Hyllian's xBR MIT, *never* xBRZ GPL-3.0 or a libretro GPL port) gets its own focused brief. The three that stayed are arithmetically trivial and carry no such risk, leaving this ticket as what it really is — the chain infrastructure everything later plugs into. One shared bind-group layout (32-byte Params UBO @0, texture @1, sampler @2) matching §4's `tex_in, sampler, params -> tex_out`; an **empty chain returns the input unchanged without touching the GPU, asserted byte-identical** rather than merely "no panic", making §4's `[]` example valid rather than tolerated. **THE TOLERANCE HARNESS FINALLY EARNED A NONZERO THRESHOLD**, exactly as predicted at W3-01b's close: `channel_delta: 1, max_mismatch_fraction: 0.0`, measured across **eleven** configs on Metal (7×13 → 256×240, sharpness 0.0–1.0) — at `channel_delta 0` mismatch ran 0–17.9% and *always* by no more than one unit (ordinary GPU-vs-CPU float rounding); `channel_delta 1` brought every config to zero. **CI pins the lower bound mechanically** by asserting `channel_delta 0` fails two of those configs, so the threshold can be neither silently tightened into flakiness nor loosened unnoticed. **The upper bound is honestly reported as loose** — the mutations fail at max delta 65–69, so they would equally reject at 3 or 10; `1` is the tightest value the *measured noise* requires, not a value the mutations forced. That distinction is the difference between a calibrated threshold and a plausible-looking number. Manifest format set for W3-02a to inherit: `{id, display_name, license, basis: Option<&str>, authorship, params}` — `basis` structured rather than prose precisely because provenance is review-enforced (`cargo deny` never inspects a `.wgsl`) and W3-02a must record its xBR basis somewhere a reviewer can find it. **A GAP CAUGHT ON REVIEW, and a new costume for a familiar failure:** `nearest` was constructed, selectable and manifest-documented but **never actually rendered by any test** — a pipeline stage can be fully wired and still never have produced a pixel, which is easy to miss precisely because everything around it looks complete. Now covered by a 2×2 → 8×8 exact block-replication test. Mutations: a real GPU `nearest` render against the sharp-bilinear oracle failed at 285/961 pixels (max delta 69); oracle-vs-oracle at sharpness 0.0 and 1.0 against the calibrated 0.6 both failed (max delta 65). **Closed one of W3-01b's four partials:** `pipeline.rs::run()` now chains PalettePass → ScalePass → ShaderChain in one call, verified byte-identical to invoking the three by hand. Single-backend (Metal) measurement, same posture as W3-01/W3-01b — but now applying to a *real* nonzero threshold, so the first CI run on llvmpipe is genuinely informative; if `channel_delta 1` proves too tight there the fix is a measured wider value with the lower-bound assertion updated in lockstep, never a silent widening. Gate verified independently: all seven exit 0, **712 passed / 0 failed / 7 ignored** (was 699), `licenses ok`, one wgpu in `Cargo.lock`.

2026-08-08 W4-02 done — **profile schema v0, loader, and `retroforge-tool`**; the biggest unblocker on the board, opening W4-05, W4-06b, W5-01 and W5-06. Versioned structs mirroring GAME_PROFILES §2 section-for-section, plus §1's two rules enforced as **two different mechanisms**: unknown keys **warn**, newer majors **reject**. `serde`'s `deny_unknown_fields` errors rather than warns, so shape-checking hand-walks the parsed `toml::Value` against a whitelist tree; and the major check runs *before* the typed deserialize, so a profile that is both newer-major and structurally broken fails with the newer-major error rather than a confusing parse error. `LoadOutcome{profile, warnings}` carries warnings out by value — and the mutation suite proves the **two swallow points are genuinely distinct**, since killing the library's collection and killing the CLI's printing fail *different* tests. **CLI collision resolved in the board at claim time:** W4-02 and W4-07 both wrote to `tools/**`, both created a `retroforge-tool` binary that did not exist, and both defined a bare `hash` meaning different things (profile-vs-ROM matching versus RA-compatible ROM hashing). W4-07 now depends on this ticket; `profile validate` / `profile hash` live under a `profile` group and `rom` is reserved, refusing with a message naming W4-07 by ticket id. Hashing is **consumed, not rebuilt** — `matches_rom` takes rf-cart's own `RomIdentity`/`RomHashes`, compares `.normalized` never `.raw`, case-insensitively, requiring an `[[identity]]` entry to match on *every* family it specifies while the profile matches if *any* entry does; mutating it to sha256-only killed 6 tests. **MY PRE-FLIGHT NOTE WAS WRONG AND THE EXECUTOR SAID SO:** I claimed `profiles/` already held examples to parse, having listed the `nes/` and `snes/` directories without checking their contents — both were empty. Two synthetic examples were authored instead, with a test walking `/profiles` that fails if any profile there does not load, making them load-bearing rather than decorative; the NES one mirrors RF-Scroller's real FORMAT.md constants to prove the schema can *express* that fixture, with nothing decoding it per the scope fence. **AN ARCH BLIND SPOT, CREATED DELIBERATELY AND RECORDED RATHER THAN LEFT IMPLICIT:** the crate lives under `tools/` rather than `crates/` *because* `validate-arch.sh` rule 3 iterates `for c in crates/*/` and never walks `tools/` — which lets W4-07's future `rom` group depend on rf-nes for trace capture without tripping the layer rule. The reasoning is sound (a dev CLI is harness-like, and the rule names the app shell and test harness as legitimate consumers) but the effect is that **anything under `tools/` is now outside the layer linter entirely**. If `tools/` grows beyond dev tooling, rule 3 should walk it with an explicit allowlist, or the exemption should be stated in ARCHITECTURE §3 — not rest on a path the linter happens not to visit. **FR-PROF-003 is not met and was correctly not faked** — filed as **W4-02a**: the SRS says validation *shall fail* without a `source` citation on every `memory_map`/`rom_map` entry, but that is not among this ticket's four criteria, so `source` shipped optional. The only ticket citing FR-PROF-003 is W5-01, a profile-*authoring* ticket — so the enforcing half was orphaned, the same shape as the FR-REND-004 gap found at W4-03b. Note GAME_PROFILES §2's own `rom_map` example omits `source`, so the spec's example violates the spec's requirement. Root `Cargo.toml` gained `tools/*` in members, out of literal scope and justified at the edit site. Gate verified independently: all seven exit 0, **745 passed / 0 failed / 7 ignored** (was 712), `licenses ok`, no new external crate in the tree.

2026-08-09 W4-06a done — **the debugger workspace exists**: pattern (2bpp CHR), nametable (32×30 + attribute quadrants), palette, OAM decode, an event timeline folding CoreEvents into scanline-stamped points, and a persisted `egui_dock` layout. All decode logic is UI-free in rf-debugger and headlessly testable; the shell holds the egui wiring. **Unblocks W4-06b**, and with it the chain to game-aware full-level reconstruction. **MY PRE-FLIGHT NOTE WAS WRONG AND THE EXECUTOR CHECKED RATHER THAN COMPLYING** — the most valuable thing in this ticket. I wrote that the viewers would "consume `rf_core_api::StateView`". **There is no live StateView anywhere:** `EmulatorCore::state_view` is implemented only by test mocks, and rf-nes does not implement `EmulatorCore` at all. Verified independently. rf-enhance had hit and documented this same gap earlier and I had not connected them. **Generalizable: check a contract has a PRODUCER, not merely a definition, before routing a ticket through it** — the third such gap after CoreEvent (W4-00) and FR-REND-004 (W4-03c). Data therefore reaches the viewers three different ways, each stated plainly: **CHR from the ROM file**, not the running core (`open_rom` already parses `NesRom` before the bytes move into the core thread) — strictly *more* read-only-safe than the `chr_peek` route I proposed, with CHR-RAM carts correctly showing "no data"; **OAM genuinely live** via a boxed `[u8;256]` on `FrameMsg`; **events genuinely live** over W4-01's `FrameBundle`, with a new `SetEventMask` that always unions the camera baseline back in so the debugger can never starve the enhanced-camera pipeline by narrowing the mask. **Criterion 1 is partially met and the panels themselves say so:** nametable and palette have no live path — `Ppu::vram`/`Ppu::palette` are `pub(super)`, invisible even inside rf-nes's own `system` module, and `NesBus` exposes only `oam()`. Decode logic is complete and tested against synthetic bytes; the panels display **"no live data"** rather than a plausible-looking fake reading. Filed as **W4-06d** (2 pts): two non-observing accessors mirroring `oam()`, smaller than implementing `EmulatorCore` and the same seam. **Two mutations earned their keep by finding gaps rather than confirming health** — swapping OAM `flip_h`/`flip_v` caught *nothing* at first because the existing test set both bits together (a bit-isolated test was added, then the mutation failed); and swapping a dock split direction caught nothing either, which exposed an **inaccurate doc comment** rather than a bug, since `graft` overwrites both children afterward. The comment was corrected, not the code. *A mutation that changes nothing is either a vacuous test or a wrong belief about the code — both worth finding.* Docking persists the **full split tree** (axis + fraction, arbitrary nesting), round-tripped through a real temp file rather than in-process. **A third compile-checked-only item**, flagged rather than glossed: nobody has opened the window. Every byte of decode logic behind the panels is tested headlessly, which is the end state the brief allowed — but the board now carries **three** human-only items (W3-03's Layers checkbox, W4-03e's camera toggle, this), all from UI tickets. **One human pass over the app would close all three.** Gate verified independently: all seven exit 0, **786 passed / 0 failed / 7 ignored** (was 745), `licenses ok`, both mode-invariant suites re-run separately and green.

2026-08-09 W4-06b done — **annotation store, profile-skeleton export, DataCrystal import, memory viewer.** Split 8→5 at pre-flight: the breakpoint engine and execution control need an instruction-level step seam that does not exist (`stepper.rs` has only `step_frame`/`step_scanline`) and went to **W4-06e**, so W5-01 was not held behind them. **W5-01 IS NOW CLAIMABLE** — all four of its dependencies are done, and with it the W5-02a → W5-02b → W5-03 chain to game-aware full-level reconstruction. **CRITERION 2 IS VALIDATED BY THE REAL TOOL:** the test spawns `cargo run -p retroforge-tool -- profile validate <path>` as a subprocess, since `tools/` is outside this write_scope — the literal CLI command run externally rather than reimplemented. **AND THE EXECUTOR CAUGHT A VACUITY THE BRIEF ONLY HALF-NAMED**, the best thing in this ticket: asserting exit 0 alone would **pass a `source` → `sourse` typo**, because `MemoryMapEntry.source` is `Option<String>`, so a misspelled key is merely an *unknown* key — which W4-02 made **warn**, not fail. The test therefore asserts exit 0 **and** no `warning:` line, then separately loads the file through `rf_profiles::load_file` and asserts actual **values**. Shape, exit code and values are three different claims, and only the third proves the export correct. **The facts-only policy is structural, not advisory** — the right answer to a rule the gate cannot enforce. DataCrystal is GFDL 1.2; the TSV schema is fixed at exactly address/size/type/label/source with **no notes or description column for prose to land in**, so a row still carrying DataCrystal's Description cell is rejected by column count with the line named, and `Annotation::notes` stays `None` on every imported row. A label byte/word cap is layered on top and documented *as* a heuristic, including that a legitimate label like "player 1 lives remaining counter" could trip it — a stated false-positive-tolerant tradeoff rather than a silent one. **Source cannot be absent by construction:** `Annotation.source` is non-optional and `add` is the sole insertion path; the exporter also re-checks, and mutation proved that is genuine defense-in-depth rather than ceremony — removing the exporter's check killed 3 tests while store-built entries still passed, i.e. the two guards catch different construction paths. That also means the skeleton stays valid once W4-02a makes `source` mandatory. **The memory viewer covers two ranges because one was not enough** — WRAM `$0000-$07FF` *and* PRG-RAM `$6000-$7FFF`, found by the executor rather than the brief: the rf-scroller demo profile's own `player_x`/`camera_x` live at `$6029`/`$602B`, so a WRAM-only viewer could not show the addresses this project's first real profile annotates. Both accessors forward existing side-effect-free reads rather than introducing an observing path. **Partially met and said plainly:** there is no egui UI to *use* the store, importer or exporter — they are library APIs with test callers, which is exactly what W5-01 consumes, and it deliberately avoids a fourth human-only item. DEBUGGER §4's fuller vision (per-hash persistence, confidence field, JSON import/export, annotation colouring) is unimplemented and unnamed by the narrowed criteria. Exported addresses serialize decimal rather than hex like hand-authored profiles — validates identically, documented rather than hidden. Gate verified independently: all seven exit 0, **825 passed / 0 failed / 7 ignored** (was 786), `licenses ok`.

2026-08-16 W1-05d done — **`ppu_vbl_nmi` is 10/10 and `crates/rf-harness/waivers.toml` now holds no waivers at all.** ROOT CAUSE was neither W1-05b's nor W1-05c's prediction: the odd-frame idle-dot skip sampled `PPUMASK` with **zero propagation delay**, against nesdev.org/wiki/PPU_registers's `PPUMASK` section — verbatim, "Toggling rendering takes effect approximately 3-4 dots after the write. This delay is required by Battletoads to avoid a crash." Nothing needed to land *earlier* (the inherited framing); `write_untimed` already runs before its own cycle's dots and was never the problem. **MEASURED, NOT SEARCHED** — the specific way W1-05c failed on this ROM was searching over register-access orderings, so this ticket instrumented instead: blargg's own source (fetched to scratchpad, nothing written into the repo) shows sub-tests 2 and 3 are one test run with `sync_vbl_delay` A=4 vs A=5 — the BG enable **one PPU dot apart** — and both expect X=8, i.e. hardware skips for the earlier write and not the later one. Instrumented, those two writes land at pre-render dots **337 and 338**, and the decision runs after dot 339, so a **two-dot latch is the only depth that accepts one and rejects the other** — arithmetic, not tuning. `Ppu::render_enable_pipe` is that latch, scoped to the skip decision (widening it to `rendering_enabled` generally is a real refinement but would change fetch behavior `sprite_hit_tests` 09/11 and both golden frames encode — left documented, not guessed). **THREE INDEPENDENT CORROBORATIONS that it is a model and not a fitted constant** (a one-parameter fix to a threshold test is exactly the shape of a fudge): sub-tests **4 and 5, the disabling-BG pair never reached before** and never consulted while choosing the depth, pass untouched; the ROM prints `08 08 09 07`, byte-identical to the expected output in its own source header; and rf-harness's independent `$6000`-protocol runner also reports 10/10. **One in-crate test changed, and its SETUP was what was wrong, not its expectation** — `odd_frame_with_rendering_enabled_skips_dot_340` poked (261, 339) and enabled rendering in the same breath, precisely the case hardware does *not* skip for; it now ticks in from dot 337, and a new sibling guards the one-dot-too-late case directly. workspace: **826 passing / 0 failed / 7 ignored** (was 825; +1 = the new guard, and the temporary measurement scaffold was deleted, not left behind). Seven-command gate all exit 0. Six canaries unregressed, from the regenerated `docs/evidence/local-gate.json`: nes6502 2,560,000/2,560,000 · nestest 8991/8991 byte-exact · sprite_hit_tests 11/11 · ppu_vbl_nmi 10/10 · both golden frames green. Accuracy table **raw 23/23 and effective 23/23 — the two agree for the first time**, there being no waived rows left. Criterion 3 re-checked mechanically: no `master_cycle` mutation outside `crates/rf-nes/src/system`, and `crates/rf-nes/src/cpu`'s only dma/stall matches are the four doc-comment mentions W1-05c left.

2026-08-16 W2-01a done — **NES APU: five channels + frame counter, `apu_test` 8/8.** Builds everything the CPU can observe through the APU's registers, which is exactly what the ROM measures: both pulse channels (envelope, sweep, length, duty sequencer), triangle (linear counter + 32-step sequence), noise (LFSR + NTSC period table), DMC (memory reader, sample buffer, output unit, IRQ, 16 rates), and the frame counter in both modes with its `$4017` delay and frame IRQ. Every unit carries the nesdev sentence it implements. Verified twice by independent implementations of the `$6000` protocol — the in-crate test and rf-harness's evidence runner ("All 8 tests passed"). **TWO FACTS NO WIKI SENTENCE SETTLES, both decided by the ROM** (MASTER_PROMPT's "the test ROM wins") and recorded on the code: (1) `$4015`'s "an interrupt flag set at the same moment of the read reads back as 1 but is not cleared" is keyed to the set the **upcoming** tick performs, not the previous one, because a register access here runs *before* its own cycle's tick — keyed the other way, `6-irq_flag_timing` fails sub-test 5 ("Flag last set too late") while 2-4 pass, and its source reads `$4015` at write+29833 and requires the second read four cycles later to come back CLEAR; (2) the `$4017` 3-vs-4-cycle parity polarity is the one `4-jitter` accepts. **ONE PARITY SIGNAL, VALIDATION STATUS STATED RATHER THAN BLURRED:** the first draft had two anti-phase parities with a comment selling the split as a virtue — that was rationalizing an unvalidated offset, so it was collapsed to one field whose frame-counter use is ROM-pinned and whose pulse-timer phase is documented as *unmeasured* (W2-01b's `apu_mixer` is the first gate sensitive to it). **DELIBERATELY NOT BUILT, listed not omitted:** the DMC's 1-4 cycle CPU stall and the double-read glitch (W2-01b — and notably `7-dmc_basics`/`8-dmc_rates` both pass without it, which is what made the split viable), the non-linear mixer and any `CoreSink` audio (W2-01b; channels expose raw outputs, and every documented output gate is unit-tested here rather than shipped unverified, since `apu_test` tests nothing audible), and PAL tables. **SCOPE-ADD** beyond `apu/**`, each path listed: `system/mod.rs` (register decode, one `Apu::tick` per CPU cycle in `tick_master`, the DMC fetch handshake through the side-effect-free `peek`, the IRQ wired-OR `CpuBus::irq_line`'s doc already anticipated), `lib.rs`, `system/tests/memory_map.rs` (one assertion encoded the old stub), and the evidence registration (`local_gate_evidence.rs`, `validate-evidence.mjs`, `TESTING.md`) that makes a gitignored Tier-A suite verifiable at all — `apu_test` is now the **fifth Tier-A-local suite**, accuracy table **24/24 raw and effective**. **HANDOFF filed: `apu_reset` has no owner ticket** — six ROMs already fetched and in the manifest under FR-CORE-024, invisible to the validators (FR-CORE-024 is cited by its siblings), and needing an `Apu::reset` path that does not exist; flagged NOT WIRED in TESTING.md. workspace: **847 passing / 0 failed / 7 ignored** (was 826; +21). Seven-command gate all exit 0. Canaries unregressed: nestest **8991/8991 byte-exact** through the `$4015` change (checked because W1-03 records that the trace annotation depends on the APU stub range — `peek`'s fixed `$FF` is untouched), ppu_vbl_nmi 10/10, sprite_hit_tests 11/11, nes6502 2,560,000/2,560,000, both golden frames, and the mode-invariant/determinism suites — that last checked deliberately, a per-CPU-cycle tick inside `tick_master` being exactly the class of change that could perturb them.

2026-08-16 W2-01b blocked-with-evidence — **the non-linear mixer is DONE; `dmc_dma_during_read4` is 3 of 5, and the other two are separately diagnosed.** MIXER (criterion 2, complete): `apu/mixer.rs` builds nesdev APU_Mixer's two lookup tables (31-entry pulse, 203-entry tnd) from the page's own constants, exposed as `Apu::mixed_output`/`mixed_sample`. Its test checks them against the page's **exact formula**, not against themselves, and *measures* the approximation rather than trusting the prose: worst deviation **4.66% at tnd index 1**, falling under the page's claimed 4% only from **index 27** up — both bounds asserted, so neither is a threshold tuned until green. No filtering, no resampling, deliberately: the page's three analog filters and EMULATION_CORES §2.3's blip-buffer downsample belong to the audio path (W2-05), and a filter here would silently change what `apu_mixer`'s cancellation design measures. DMC DMA STALL (criterion 1, partial): the halt lives in `CpuBus::read` — the only place it can, since nesdev's DMA page says "DMA can only halt on CPU read cycles", which is also why `dma_2007_write` passes with no special case — as halt + dummy + optional alignment + get, re-issuing the CPU's read on every no-op cycle per "the 6502 core repeats the last read cycle indefinitely". **These five ROMs print nowhere but the screen** (PRG-RAM stays all-zero: blargg's older shell, a manifest protocol mistag of the same class W1-05b found on `sprite_hit_tests`), so the test reads the PPU nametable. Measured: `dma_2007_read` matches documented CRC `5E3DF9C4`, `dma_2007_write` and `read_write_2007` self-report `Passed`; **`dma_4016_read` needs exactly 1 extra `$4016` read and this engine makes 3** (nesdev itself says "1 or 3", so the count is alignment-dependent, but no configuration tried reaches 1), and **`double_2007_read` is not a DMA question at all** — it needs an unimplemented `$2007` double-read PPU quirk, which lives in `ppu/**` and so could never be in this ticket's scope. **THREE CONFIGURATIONS MEASURED, NOT ASSUMED** (re-read on halt+dummy+align; on dummy+align only; parity flipped — the last strictly worse, the first three ROMs stop printing), plus nesdev's load-vs-reload halt scheduling, which changed nothing measurable. Block note records what must be established before retrying: **a model of which address the halted 6502 holds on each no-op cycle** — every configuration assumes it re-issues the same read, and the 1-extra case implies otherwise. A W1-05c-style split is proposed for Brad in the notes. `apu_test` stays **8/8** with the stall in place, and the ROM test asserts the measured 3-of-5 status **exactly**, so neither a regression nor a fix can pass silently. workspace: **852 passing / 0 failed / 7 ignored**; seven-command gate all exit 0; evidence regenerated (nestest 8991/8991, ppu_vbl_nmi 10/10, apu_test 1/1, sprite_hit_tests 11/11).

2026-08-16 W2-01b done (amended) — **Brad ruled the split.** Criterion 1 is AMENDED to the three `dmc_dma_during_read4` ROMs the DMA model actually explains (`dma_2007_read`'s documented CRC, plus `dma_2007_write` and `read_write_2007` self-reporting `Passed`), which is exactly what the evidence supports; criterion 2's ROM-level `apu_mixer` RMS check moves to **W2-05**, which builds the audio capture path it needs (the mixer LUTs themselves are done, and unit-tested against nesdev's exact formula with the approximation's error measured, not assumed). The two residual defects become **W2-01c** (the `$4016` no-op-cycle bus-address model — needs the BreakingNESWiki/Fiskbit references, and carries a do-not-retry-without note so the same three configurations are not re-measured) and **W2-01d** (the `$2007` double-read PPU quirk, which lives in `ppu/**` and could never have been inside W2-01b's `apu/**` write scope). Rationale for amending rather than leaving blocked, same as W1-05c's: the ticket bundled defects the work itself proved independent, and leaving it blocked held **W2-04 (save states) and W2-05 (audio)** — and through them W4-10 and the W5-04 MVP — behind a `$4016` read-count question they have nothing to do with. Board: 93 → **95 tickets / 446 pts**; W2-04 and W2-05 are claimable again.

2026-08-16 W2-04 done — **NES save states, battery SRAM, and a full-machine state hash.** `rf-nes` now serializes every byte of machine state behind `rf-core-api`'s stream traits — CPU registers and interrupt latches, bus counters, the whole PPU (VRAM, palette, OAM, loopy registers, sprite-evaluation units, the odd-frame render-enable pipe, the A12 edge filter), the whole APU (every channel's phase and timer, the frame counter's cycle and pending `$4017` reset), WRAM, mapper registers and battery PRG-RAM. **Regions, not chunks**: SAVE_STATES.md §2 gives chunk ownership to core crates, but `rf-state` is in `validate-arch.sh`'s FORBIDDEN list for them, so `rf-nes` owns each region's payload encoding and `retroforge` — the only layer allowed to know both — pairs regions with tags. **COMPLETENESS IS COMPILER-ENFORCED**: every `save_*` destructures its type exhaustively with no `..`, so a new field fails the build until handled; chosen over bincode derives, which would have forced a dependency into `rf-core-api`, committed to ZERO by W0-04. **THE WIDENED HASH FOUND A REAL DEFECT ON ITS FIRST RUN** — discharging this ticket's HANDOFF note turned `mode_invariant_corpus` red on the sprite-overlay entry with *identical video hashes and different state hashes*: W3-05a's overlay channel is enhancement state living inside the `Ppu` struct, so serializing the whole PPU put mode-dependent bytes into a CORE chunk, which ARCHITECTURE §3 forbids outright. Excluded, with the reasoning recorded at the exclusion site; enhancement state belongs in `ENHC`. A partial hash could never have surfaced that. **`hash_kind` moves `reachable-v1` → `full-v1`** — a new value, never a silent redefinition (SAVE_STATES.md §3's own words), and rf-harness's two 5-minute replay suites, which compute `reachable-v1` from an independent reimplementation, were **re-run green in release** (38.8s + 39.4s) because the ordinary gate never runs them. The "not a full-machine hash" caveat is deleted from `stepper.rs` rather than softened. Acceptance: roundtrip asserted at BOTH layers, each restoring into a fresh machine, plus an anti-tamper test without which it would pass vacuously; `.sav` persistence keyed by normalized ROM hash (absent = first boot, wrong size refused, never padded); golden `.rfstate` fixture checked in with an `#[ignore]`d regenerator so it cannot be used to turn a red test green; an ENHC+PROF state loads in Accuracy with both chunks warned and the machine hash-identical; a foreign-ROM state refused AND the machine proven untouched after. Modal split to **W4-11** (Brad's ruling, behind W4-09's egui harness). workspace: **862 passing / 0 failed / 8 ignored**; seven-command gate all exit 0; canaries unregressed (nestest 8991/8991 byte-exact, ppu_vbl_nmi 10/10, apu_test 8/8, sprite_hit_tests 11/11, nes6502 2,560,000/2,560,000, both golden frames, mode-invariant + determinism green).

2026-08-16 W2-05 done — **Audio output: ring, dynamic rate control, the audio clock, and the `apu_mixer` gate.** The core decimates its 1.789 MHz mixer output to 48 kHz by integrating the area under the piecewise-constant signal over each output period (exact anti-aliasing for a piecewise-constant source; documented as a narrower implementation than EMULATION_CORES §2.3's blip-buffer wording, and an audio-quality-only upgrade if anyone wants it) and drains it through `CoreSink::audio`. `rf-audio` holds the pieces — rtrb SPSC ring, a proportional ±0.5% rate controller, a rubato resampler, and nesdev's output-stage filters (90/440 Hz high-pass, 14 kHz low-pass) — each unit-tested headlessly; `retroforge::audio_out` is the policy layer and the audio clock. **SOAK RUN ON THIS MACHINE** (macOS CoreAudio, release): **18,033 frames in 300 s = 60.1 fps, ZERO underrun samples**, final correction 0.99811, fill 0.000..0.734 — and that 60.1 fps *is* the audio clock working, since the wall-clock pacer stands down whenever a device is streaming. **TWO REAL FINDINGS, both from tests rather than review:** (a) the rate controller's **sign was inverted** in its first draft behind a plausible "a filling ring must be drained faster" comment — the ratio is output-over-input, so a filling ring must produce *fewer* samples, and only the closed-loop convergence test caught it (a sign-only test would have agreed with the bug); (b) rubato's `max_resample_ratio_relative` is **reciprocal-symmetric**, so 1.005 allows [0.995025, 1.005] and *rejects* the 0.995 the controller produces at full downward authority — a naive construction would have failed the first time a ring fully drained. Both are now in TECH_STACK's rows. **THE `apu_mixer` GATE'S FIRST VERSION WAS VACUOUS** and a deliberate mutation proved it: "the quietest eighth is quiet" passed with the `tnd` LUT scaled **+20%**, because it measured the idle silence *before* the first beep. Re-anchored to the section between the two beeps, its sensitivity is now recorded from that mutation — square 0.061 → 0.31, dmc 0.060 → 0.21 against a 0.10 limit. `triangle` and `noise` are structural-only with the reason stated (noise's section is *meant* to be loud), never a threshold picked to pass. **FINDING FOR LATER:** triangle's residue is 0.092 where square's is 0.061 and the floor is 0.057 — a small but real inaccuracy in the triangle's level or weight, printed every run, written down rather than smoothed over. cpal is behind `rf-audio/device` + `retroforge/audio`, both **off by default**, so CI (which installs only cc65) cannot go red on a change unverifiable from a dev machine. workspace: **885 passing / 0 failed / 8 ignored**; seven-command gate all exit 0; canaries unregressed (nestest 8991/8991 byte-exact, apu_test 8/8, ppu_vbl_nmi 10/10, sprite_hit_tests 11/11, nes6502 2,560,000/2,560,000, golden frames, mode-invariant + determinism).

2026-08-16 W2-06 done — **Gamepads, hotplug routing and persisted remapping.** `gilrs` is wrapped in `rf_input::PadBackend` as TECH_STACK's row asked — and the wrapper buys the thing that matters more than a future SDL3 swap: **hotplug is a unit test rather than a human unplugging a controller.** Connect/disconnect/reconnect, sticky port assignment (unplugging player 1 must not promote player 2), a pad yanked mid-press releasing everything it held, more-pads-than-ports, and an unassigned pad's presses going nowhere are all scripted against a fake backend. Bindings persist to `<config>/retroforge/bindings.rfbind`, forgiving on load (one stale line is skipped with a warning, not fatal) and never overwriting a corrupt file the user hand-edited. **TWO DEFECTS THE FIRST DRAFT SHIPPED, both found before close:** (a) `KeyMap::bind` dedupes by KEY, so a capture-style remap left the **old key still working** alongside the new one while the UI showed only the stale one — `KeyMap::rebind` is now the remap operation, and `bind` keeps its own semantics because binding both shifts to Select is legitimate (the pad side stays many-to-one on purpose: the default maps d-pad *and* stick to the same buttons); (b) `input_map::map_key` covered only W1-07's eight keys, so a user who bound Start to `Q` would have found **`Q` silently dead** — the egui translation dropped it before the keymap saw it. The table now covers every `rf_input::Key`, with an inverse and a test that the two agree for every key, since a one-way table is exactly how that returns. W1-07's `unbound_keys_map_to_none` is **amended, not re-baselined**: it now pins that keys no binding can name (F1, Insert, PageUp) still map to None. **UI verification stated honestly:** the Controls window is built here rather than split (unlike W2-04's modal, which Brad split — there it was one of six criteria; here the UI is named in the criterion and is one window), and what was verified is the whole binding/persistence/routing layer headlessly plus a 20-second app launch with `--features gamepad,audio` in which both the gilrs backend and the CoreAudio device opened cleanly; what was **not** verified is clicking through the window itself, which needs W4-09's egui harness. `bindings.rfbind` is explicitly **not** a CONTRACTS §3 public commitment — recorded in its module doc rather than left to be inferred from its version number. gilrs is behind off-by-default features, same CI call as W2-05's cpal. workspace: **918 passing / 0 failed / 8 ignored**; seven-command gate all exit 0, plus a featured clippy run (the plain workspace run does not compile the `cfg`'d paths). Evidence deliberately not regenerated — `validate-evidence`'s coveredPaths are all under `crates/rf-nes/src/`, checked rather than assumed.

2026-08-16 W2-07 done — **ROM library, normalized-hash identity, per-game settings.** Scans configured folders and identifies every ROM by the hash `rf-cart` computes from **content** — never the filename, never the extension — so a renamed or re-dumped cartridge is one game across the library, its settings and its save states. No network fallback anywhere (NFR-005): an unparseable ROM is still listed and still playable, shown unrecognized with the reason kept, per FRONTEND_UI §3.1's "generic card". **NFR-010 / D-006 is tested with real symlinks, not asserted:** two unit tests build actual trees — a directory symlink pointing back at the root (which recurses forever without the canonical visited set) and symlinks pointing *out* of the root, both directory and file. The escape is refused with a diagnostic naming it (FM-15), never silently followed and never silently skipped, because a scan that quietly drops half a library looks identical to one that found nothing. **G-21's point made testable:** `library::first_run_state` is a pure function of (roots, scan), so "no folders configured" vs "folders configured but empty" being *different* messages is a unit test rather than something only a rendered grid could show — that was the substance of the review finding, and it would otherwise have been unverifiable here. **Per-game settings** live one file per game named by hash (a corrupt index would cost every game's settings; a corrupt per-game file costs one), and **unknown keys are preserved** across load/save so an older build opening a newer build's config cannot silently delete settings it could not read — W3-02a's shaders and W4-05's toggles will land in this file, and that property is what makes it safe. **Wired, not shelved:** opening a ROM identifies it, loads its settings, and applies the overlay *before* the core starts; toggling persists immediately with no Apply button. Law 6 holds — the default is Accuracy/off, so only a deliberately configured game comes back configured — and a ROM this build cannot identify gets no settings key at all, since settings under an uncomputable hash would eventually apply to the wrong game. Library roots persist in their own minimal file, deliberately the smallest thing that works because **W2-08 owns app-wide settings and will absorb it**; roots are stored as the user chose them, never canonicalized (a removable drive's canonical path is not stable across mounts, and containment resolves at scan time anyway). Same honest UI limit as W2-06: the window is built and the app launches cleanly, but clicking through it needs W4-09 — everything the window *displays* is verified headlessly. workspace: **938 passing / 0 failed / 8 ignored**; seven-command gate all exit 0 plus the featured clippy run.

2026-08-16 W2-08 done — **App-wide settings (Video/Audio/Paths), `settings.toml`, Esc overlay menu.** Three tabs per FRONTEND_UI §2, persisted under the platform config dir per §7; `toml` + `serde` were already sanctioned and already used by rf-profiles/rf-harness, so no new dependency class and no TECH_STACK edit. **Unknown tables and keys are preserved** across load/save — the same commitment `game_settings` makes, because this file *will* grow (W3-02a shaders, W4-04 plugins, W4-05 toggles) and an older build silently deleting a newer build's settings is quiet damage a user notices far too late. A malformed `[audio]` also falls back on its own without costing the user their `[video]`. **Absorbed W2-07's `library.rflib` exactly as that ticket promised:** folders now live in `[paths] library_folders`, and the legacy file is read once, **unioned** in (not replacing), then deleted — so nobody loses folders and no two files disagree about what the library is; idempotent and tested, including the not-ours case. **Honesty about what applies when:** vsync, audio device and latency are owned by objects created at startup, so each says "takes effect on restart" *on the control* — a settings screen that lies about one thing gets distrusted about everything. No Apply button anywhere. **Menu entries this build cannot honour are disabled and labelled with their ticket** rather than silently absent: the Esc menu shows states (W4-11) and switch mode (W4-05) greyed, and the library's per-game context menu has copy-hash and copy-path working with game settings (W4-05) and author profile (W9) labelled. **§7 divergence recorded, not silently reconciled:** §7 wants `games/<sha256>/` as a directory while W2-07 shipped `games/<hash>.rfgame` flat; the directory shape only earns its keep once a second artifact exists, so W4-11's thumbnails is the ticket that should reconcile both with a migration. Same UI limit as W2-06/W2-07 — the windows are built and the app launches cleanly, but clicking through needs W4-09; everything they read and write is verified headlessly. workspace: **944 passing / 0 failed / 8 ignored**; seven-command gate all exit 0 plus the featured clippy run.

2026-08-16 W2-09 done (amended) — **Nightly Tier-B tier, criterion baseline, regression gate — and the tier earned its keep on its first run.** Delivered: `.github/workflows/nightly.yml`, `rf-harness`'s `tier_b_suites` binary, `benches/baseline.json` with real measured numbers, `scripts/bench-compare.mjs` and its own test suite. **THE TIER-B TIER FOUND SEVEN REAL ACCURACY FAILURES IMMEDIATELY** — `ppu_open_bus` ("write to any PPU register should set decay value"), both `cpu_exec_space` arms (PPU open bus; APU write-only ports + unallocated `$4018-$40FF`), `cpu_dummy_writes_ppumem` (675 errors, 42 opcodes), `cpu_dummy_reads` (never reaches its own init), `oam_stress` (CRC mismatch), `ppu_read_buffer` (times out at 600 frames); two ROMs pass. Brad ruled: file a ticket and waive. **W2-19** owns them, each quoted verbatim in `waivers.toml`, and its last acceptance criterion is that those waivers be *deleted*, not re-dated. **The waiver mechanism's teeth were verified by running it, not by reading it:** an expired waiver fails the run (checked with `--today 2026-12-01` → exit 1), and a waiver over a ROM that has *started passing* also fails ("delete the waiver rather than leaving it to mask the next failure"). Unfetched ROMs count as skipped, never as passes, and a run where nothing executed is a failure — the three ways a nightly usually goes quietly green. **Criterion 5 was not implementable and is split to W3-07** (Brad's ruling): `CoreConfig::accuracy_mode` is never plumbed into rf-nes and EMULATION_CORES §5's compatibility switches do not exist, so an accuracy-vs-compat diff would compare one path against itself and pass forever — the vacuous shape this session has spent its time removing. W3-07 owns the switch *and* the diff together, because either without the other is decoration. **NFR-002 is now measured rather than assumed and passes with headroom: 1.11 ms/frame against a 2 ms budget** — which needed a bench that did not exist, since the closest existing one ticks the PPU alone (0.356 ms) and putting the budget on it would have been an overstatement dressed as a measurement. **The threshold script has its own tests and the nightly runs them first**, because a regression gate that has silently stopped enforcing anything passes either way; they cover both sides of every rule, including R-C2's core one (numbers moving without `meta` moving are refused, checked against the committed file via `git show`). workspace: **944 passing / 0 failed / 8 ignored** (unchanged — this ticket is a workflow, a binary, a bench and a script). **The workflow file itself is unverifiable from a dev machine** — GitHub Actions cannot run locally — so every step in it was executed by hand first, and that is the honest limit of this close.

2026-08-16 W2-12 done — **The five fetched-but-never-run Tier-A CPU suites are executed, and wiring them found more than it wired.** 4 of 7 ROMs pass (`instr_timing` 1/1, `branch_timing_tests` 3/3); 3 are waived against the newly-filed **W2-20**. Accuracy table 31 rows, 28 pass, 0 effective fails. Every "NOT WIRED (W2-12)" marker in TESTING.md §4 is deleted. **FINDING 1, the one that nearly went wrong: a wrongly-wired ROM is worse than an unwired one.** `branch_timing_tests` was tagged `six_thousand`; run that way all three report "signature never became valid" — indistinguishable from a hang — and this ticket's FIRST run duly recorded three FAILURES. They pass: 2005-era RAM-result ROMs like `sprite_hit_tests` (`$00F8` = 1, screen says "BRANCH TIMING BASICS PASSED"). Waiving them on that first reading would have manufactured three false failures and buried them under a ticketed waiver — a worse state than the honest gap this ticket set out to close. The nametable probe that caught it is the same technique W2-01b needed. **FINDING 2: passing 2,560,000 opcode vectors and a byte-exact nestest trace does not mean the CPU is right.** `cpu_interrupts_v2` fails at `2-nmi_and_brk` and `cpu_timing_test6` fails at `FAIL OP :$00` — opcode `$00` **is** BRK, so two independent ROMs point at one instruction from different directions. Per-opcode vectors never deliver an interrupt mid-instruction and nestest's trace never takes one, so the gap was structurally invisible to both headline CPU gates. **FINDING 3, separate:** `instr_test-v5` stops at `AB ATX #n` — the unstable illegal opcode `$AB`, a convention mismatch, and note nes6502's 2.56M cases cover `$AB` under SingleStepTests' convention and pass, so the two can disagree. **New `screen_text` protocol** because `cpu_timing_test6` was scoreable no other way (verdict only on the nametable): scored by blargg's own "if a test prints 'passed', it passed", with a ROM printing *no* verdict scored as a failure — a suite that stops printing has stopped testing. Also gives `dmc_dma_during_read4`'s screen-only family a home. **Deliberately not absorbed:** `sprite_overflow_tests`' suspected mistag and `apu_reset` keep their honest flags rather than being quietly fixed while nearby. workspace: **944 passing / 0 failed / 8 ignored**; seven-command gate all exit 0; evidence regenerated on a clean tree.

2026-08-16 W2-11a done — **Alter Ego is reclassified from "public-domain" to `no-license-grant-fetch-only`; the PD label was not merely informal, it was wrong.** The board's one HUMAN DECISION REQUIRED ticket, ruled by Brad. `alter_ego/notes.txt`, shipped inside `alter_ego.zip`, says verbatim "the game is released as freeware, not Public Domain" — Shiru grants do-whatever-you-want on code/SFX/graphics, but game concept, characters, title (Denis Grachev) and music (Kulor) are rights-reserved, and the artifact this project pins is the whole zip, not Shiru's share of it. **WHY THE FIELD MATTERS:** `license_status` is what the no-vendor/no-rehost rule (TESTING §3, design review G-43) keys on. Under "public-domain", nothing stopped a future ticket from vendoring or re-hosting an archive containing rights-reserved music; under `no-license-grant-fetch-only` that is already forbidden by the same rule governing every other external oracle. Behaviourally a **no-op today** — fetch-hash-verify-run from the author's own site is exactly how the fixture is already used — so the change costs nothing and closes a latent hole. The concrete forward constraint is recorded in the manifest: `mirrors` stays **origin-only**, since adding a bundler URL would be re-hosting by proxy. **LEDGER LAW CAUGHT A MISTAKE IN FLIGHT:** the first edit rewrote D-001's text in place, which DECISIONS.md's own header forbids ("Append-only… Amendments get new rows, never edits"). Reverted to the strikethrough-plus-pointer form RISKS.md already uses, with the real decision appended as **D-008**. **SCOPE AMENDMENT (vetoable):** the ticket enumerated two prose sites to fix and there were three — SRS **FR-CORE-026**'s normative text also read "Alter Ego (PD)". `docs/SRS.md` was added to `write_scope` at execution time and recorded in the ticket rather than edited silently; a requirement doc left asserting a retracted claim is the instance that would matter most. RISKS **R-16(b) is closed**; R-16(a) (fixture-engineering bias) stays open, because reclassifying a licence does nothing about it, and (b)'s old trigger "anyone challenges Alter Ego's PD status" is retired — the project no longer makes a PD claim to challenge. **HONEST GAP, now stated in TESTING §3:** the no-vendor rule is **documented, not mechanically enforced** — `license_status` is parsed and carried by `rf_harness::manifest` but nothing gates on it; the actual guard against accidental vendoring is `/roms/` being gitignored (NFR-006) plus review. **VERIFIED, not assumed:** no test in the workspace parses the real `tests/rom-manifest.toml`, so a green `cargo test` proves nothing about a manifest edit — checked directly (`fetch-test-roms alter-ego-rom` reaching artifact lookup means the file parsed), with a negative control confirming the parser is not lenient (`license_status = "bogus"` → TOML parse error at the exact line), then restored byte-identical. Gate: fmt 0 · clippy 0 · test 0 (**944 passed / 0 failed / 8 ignored**, unchanged — a docs+manifest ticket) · arch 0 · plan 0 · traceability 0 (now **9 decisions**, D-008 picked up) · evidence 0 · `licenses ok`.

2026-08-16 W2-20 done (amended) — **Two real interrupt defects, one oracle clash, and a third ROM that turned out not to be a CPU bug at all.** The ticket said to assume `cpu_interrupts_v2`'s `nmi_and_brk` and `cpu_timing_test6`'s `FAIL OP :$00` shared a cause and try to refute it. **They did share one, and it was not BRK.** (1) The `BRK`/`IRQ` **hijack tested the NMI level**, and the NES holds NMI asserted for the whole of vblank (until `$2002` is read or PPUCTRL bit 7 cleared) — so a *serviced* edge kept hijacking every `BRK` for the rest of the frame. blargg's `2-nmi_and_brk` is built to catch exactly this: its NMI handler ends `bit SNDCHN`/`rti`, never touching `$2002`. Its 5-clock hijack window measured **8 clocks wide** and its first three rows printed `36 00` instead of `27/26/26 36` — the handler ran twice, the second run overwriting `nmi_flag` with BRK's own B-set push. Now keyed to the sticky edge latch (new `CpuBus::nmi_edge_pending`). (2) **Interrupt-entry sequences polled.** nesdev: "The interrupt sequences themselves do not perform interrupt polling, meaning at least one instruction from the interrupt handler will execute before another interrupt is serviced" — `run_cycled`'s own doc asserted the opposite. The latch still updates; only the poll is suppressed, so an NMI landing in BRK's cycles 6-7 waits for the handler's opening `SEC` and pushes 27, not 26. **`cpu_timing_test6` PASSES on that fix alone** — its "FAIL OP :$00" was never a BRK *timing* bug. **METHOD NOTE:** the fix was driven by the ROM's own source header (`2-nmi_and_brk.s` prints the expected table verbatim), and graded on **row positions**, not on the verdict — the pass signal was "hijack rows exactly 5 wide at positions 4-8", because a fix that changes the width without seating it correctly looks like progress and isn't. A structural suspicion I held going in (that cycle 1 was never sampled, giving the edge detector a blind spot) was **wrong** — `CountingBus::new` already takes an initial end-of-cycle-1 sample with `count: 1`; reading the code before "fixing" it saved a regression. **`$AB` IS AN ORACLE CLASH, NOT A BUG (Brad's call):** `LXA`/`ATX` is genuinely *unstable* — its magic constant is an analog artifact varying by chip and temperature. Measured both directions rather than argued: `$FF` gives `instr_test-v5` **16/16** with exactly **1 of 105** unofficial opcodes failing nes6502 (that opcode), `$EE` the exact reverse. Ruled `$FF`, because `docs/MVP.md` §3 makes `instr_test-v5` an acceptance item while scoping its vector requirement to "100% **official** opcodes". Cost: one named exception in each of the two vector runners — and the exclusion **runs the opcode anyway and errors if it starts passing**, counts toward `opcodes_tested` (256, so the partial-fetch guard and `validate-evidence.mjs` stay meaningful), and is written into `docs/evidence/local-gate.json` as `vectors.excluded` **even when empty**, since an absent key reads as "nothing was excluded" whether or not that is true. Both guards mutation-tested (reverting to `$EE` fires "DELETE the exception"). **SPLIT (Brad):** fixing test 2 unmasked test 3, `3-nmi_and_irq` — an **APU frame-counter IRQ timing** defect, not a CPU one: the IRQ is recognised ~2 CPU cycles early and the error alternates with iteration parity, so the ROM's seven identical rows come out alternating 21/20. Filed **W2-21** with the evidence *and* with the obvious wrong turn pre-refuted: the `$4017` 3-vs-4-cycle polarity is NOT the cause (flipping it only moves which iterations are wrong). **VACUOUS-GATE FINDING from that experiment:** `Apu::on_apu_cycle`'s doc claims the polarity is "ROM-pinned … measured" by `apu_test/4-jitter`. **It is not** — `apu_test` passes 8/8 with the polarity flipped either way. Recorded in W2-21; a doc comment asserting a measurement that does not exist is worse than one admitting the gap. **SCOPE AMENDMENTS (both vetoable, both recorded):** `crates/rf-harness/**` added to write_scope, because the local gate runs its own vector runner and the `$AB` decision was not implementable without the exclusion existing in both. Gate: fmt 0 · clippy 0 · test 0 (**944 passed / 0 failed / 8 ignored**) · arch 0 · plan 0 · traceability 0 · evidence 0 · local-gate 0 — nes6502 2,550,000/2,550,000 over 255 scored opcodes, nestest 8991/8991, accuracy table 31 rows. Both `#[ignore]`d 5-minute replay goldens re-run under `--release` and **UNMOVED**, so no re-baseline — stated explicitly because `cargo test --workspace` reports them ignored and would have gone green while they were stale.

2026-08-16 W2-19 done (amended) — **All seven Tier-B waivers DELETED, not re-dated; the nightly runs green with none.** Four ROMs turned out to be ONE bug, and the ticket predicted three of them: **the PPU has its own open-bus latch, separate from the CPU bus's** — blargg's `ppu_open_bus` readme opens with exactly that sentence ("Unlike other open-bus addresses, the PPU ones are separate") and this crate had only the CPU-side one, passing it into the PPU. Implementing the decay register to the readme's table fixed `ppu_open_bus`, **both** `cpu_exec_space` arms and `cpu_dummy_writes_ppumem`. Per-bit decay clocks were forced by the ROM, not chosen: its tests 7 and 9 refresh *part* of the register in a loop for a full second and then require the **unrefreshed** bits to have decayed anyway, which one shared timer cannot do. Decay ages once per frame rather than per dot — nesdev and the readme both give the constant as "about 600 ms… some decay sooner, depending on the NES and temperature", so 36 frames is used because it is what the documentation says, not because it is what makes the test green. **SECOND BUG, found by measuring rather than reasoning:** `Controller::default` had `shift_index = 8`, so a pad that had never been strobed read back as *exhausted* and returned 1 on read **#0** of a session. `cpu_exec_space_apu` catches this because it executes code from all 256 addresses in `$4000-$40FF`, each of which must read back `$40` — the address high byte still on the bus, which happens to be `RTI` and returns it to the loop; at `$4016` the pad ORed in bit 0, the byte became `$41` (`EOR`, *two* bytes), and execution derailed into the ROM's own `BRK` trap ("Mysteriously Landed at"). Isolated by patching `$4016`/`$4017` to pure open bus — the ROM then passed all 256 — then confirmed by instrumenting the first read. **BUDGETS: PROVEN INSUFFICIENT, NOT RAISED UNTIL GREEN.** The ticket forbade the latter and it was the easy wrong move, so completion frames were bisected first: `ppu_read_buffer` needs ~1300 against a budget of **600** (and the ROM says so on screen while it works — "This next test will take a while. In order to distract you with entertainment, art is provided."), `oam_stress` ~3620 against **3600** — short by **twenty frames**, a third of a second, which is exactly why it reported a partial CRC instead of an obvious timeout. New budgets 2000/5400, ~1.5× the measured need. **THIRD PROTOCOL MISTAG IN THIS PROJECT:** `cpu_dummy_reads` never writes the `$6000` signature at all — screen-only — so under `six_thousand` it read as "never reached its test-status init" and was waived as a hang. It **passes, in under 200 frames**; never slow, never broken. Same class as `branch_timing_tests` and `cpu_timing_test6` (W2-12), so the rule now has three data points: **an unexplained "signature never valid" is a suspected protocol mistag before it is a bug.** Fixing the tag alone would have moved the ROM onto `tier_b_suites`' SKIP list, trading a false failure for a silent gap, so that binary gained a `screen_text` path. **SAVE-STATE DESIGN CHANGE:** the decay register is real machine state (`$2000`-`$2006` reads return it), so it entered the `PPU_` chunk — and a single global `CHUNK_VERSION` turned out to be the wrong shape the moment ONE chunk changed, since bumping it would have declared `CPU_`/`APU_`/`WRAM` changed too and made the reader reject four chunks byte-identical to what it already understands. Replaced by a per-tag lookup of `rf-state`'s own `TagInfo::current_version` — writer and reader are now literally the same number, `PPU_` alone went to 2 — and two test fixtures that hardcoded version 1 were switched to the registry, a hardcoded 1 having silently become a `CannotMigrate` fixture the moment a version moved. **FINDING, FLAGGED NOT FIXED, and it is owed before the first tagged release:** `rf-state`'s `MigrationRegistry` has **no production user** — the app never calls `Container::decode` at all yet — and this, the first real payload bump, could not have used it anyway, because the migration (append 9 zero bytes to a v1 `PPU_` payload) is NES payload knowledge and `rf-state` is forbidden to hold any. So **FR-STATE-005 is not actually exercised by anything today**: `golden_v1.rfstate` is built from dummy 16-byte payloads and pins the container *envelope*, not payload compatibility. Nothing is broken (W5-05 is the release ticket), but a real `PPU_` v1→v2 migration and a decision about where migrations may live under the layer rule are owed before release. **SCOPE AMENDMENTS (vetoable, recorded):** `tests/rom-manifest.toml` (the protocol tag and both budgets live there, and criterion 5 is explicitly about a budget), `crates/retroforge/**` and `crates/rf-state/**` (the wire-format change), `crates/rf-harness/**` (the `screen_text` runner). Gate: fmt 0 · clippy 0 · test 0 (**946 passed / 0 failed / 8 ignored**) · arch 0 · plan 0 · traceability 0 · Tier-B nightly 0 (**9 passed, 0 failed, 0 waived, 5 not fetched** — the 5 are `golden_frame`/`audio_rms` protocols with no Tier-B runner plus unfetched ROMs, counted as skips and never as passes). Both `#[ignore]`d 5-minute replay goldens re-run under `--release` after the controller change and **UNMOVED** — the check that matters for a change to input state and one `cargo test --workspace` cannot make. Both `.rfstate` golden fixtures DID move (once for the payload, once for the controller) and were regenerated through their own documented `--ignored` commands, never edited to go green.

2026-08-17 W2-21 done (amended) — **`cpu_interrupts_v2` passes all five sub-tests, and `waivers.toml` now holds NO waivers at all.** All ten ever raised — seven Tier-B (W2-09), three Tier-A CPU (W2-12) — are gone, every one deleted because the ROM passes rather than re-dated. **The ticket predicted one APU defect and was right, but fixing it exposed two more, each invisible until the one before it was fixed** — a multi-sub-test ROM reports only its FIRST failure, so "one ROM red" was never one bug. (1) **The CPU sees the APU's IRQ one cycle after the APU raises it.** `Apu::irq_line` now returns a view latched before each tick's work — the same shape the PPU's NMI path already had via `NesBus::nmi_level_latch`, which is what made the omission findable at all. Without it `3-nmi_and_irq` recognised the frame IRQ a cycle early, and since the `$4017` write delay carries its own 3-vs-4-cycle parity rule, the ROM's **seven identical rows came out alternating 21/20**. **Deliberately not fixed by moving the frame counter:** a reset delay of 4/5 instead of 3/4 makes the same ROM pass and is the wrong fix — blargg's `apu_test/6-irq_flag_timing` pins the flag itself to "29831 clocks after writing $00 to $4017", which that would break by a cycle. The flag is set when the wiki says; the CPU's *view of the line* lags. Measured both ways before choosing. (2) **The OAM-DMA get/put phase was backwards.** nesdev says the power-on phase is random, so the crate picked one and said so; `4-irq_and_dma` pins it against hardware. Under the old phase the DMA ran one cycle short and the ROM's `8`/`9` boundary landed at `+526` where hardware puts it at `+527` — **with all 528 other rows already matching**, which is exactly what localised it to DMA length rather than to the poll. An arbitrary choice resolved by measurement; the invariant the unit tests protect (the two alignments differ by one cycle, {513, 514}) is untouched, and the parameter was renamed `start_cycle_odd` → `needs_alignment_cycle` because the parity was never the point. (3) **A taken, non-page-crossing branch polls interrupts a cycle earlier than every other instruction.** `5-branch_delays_irq` states the rule and flags the single differing row `*** This is the special case`. Implemented with one more sample of history in `CountingBus` plus a flag set only on that exact branch shape. **RE-BASELINES, each with its reason, none taken to go green.** `rf_scroller_split_timing`'s two frozen histograms moved by three writes between adjacent scanlines — `total` (1182) and `later_than_18` (734/448) both unchanged, so what they guard is unaffected. The **rf_scroller 5-minute replay goldens moved**, and that one is worth reading: a one-cycle DMA change shifts rendering every frame, so the pixels *had* to move — but the three checks that make those goldens mean anything all passed FIRST, and are asserted before the frozen comparison: recording vs **independent** replay byte-identical, every recorded periodic state hash matched, and the anti-vacuity witnesses (`player_x` reaching `PLAYER_X_AT_END`, `columns_streamed` reaching `COLUMNS_STREAMED_AT_END`) unchanged. **The game plays out identically; only the pixels moved.** That distinction is W2-11's lesson — a replay can look healthy by hashes while the player has died and returned to the title screen — and it is why those witnesses exist. Alter Ego's goldens did **not** move. Five unit tests encoded the superseded conventions and now assert the corrected ones, including the lag itself so it is pinned rather than tolerated. `irq_line_delayed` is serialized (APU_ → version 2, via the per-tag registry W2-19 built): it is one cycle behind the flags by design, so recomputing it at load would make a restored machine see the line earlier than the saved one did. **SCOPE AMENDMENTS (vetoable, recorded):** `crates/rf-harness/**` (frozen histograms and replay goldens live in its tests) and `crates/rf-state/**` (the APU_ bump). Gate: fmt 0 · clippy 0 · test 0 (**946 passed / 0 failed / 8 ignored**) · arch 0 · plan 0 · traceability 0 · evidence 0 · Tier-B nightly 0 (9 passed, 0 failed, **0 waived**, 5 not fetched) · both 5-minute replays re-run under `--release` and green.

2026-08-17 W2-01c done (amended) — **`dma_4016_read` passes, and the ticket's own hypothesis was aimed at the wrong layer.** Its notes said "DO NOT RETRY WITHOUT a model of WHICH ADDRESS the halted 6502 holds on each no-operation DMA cycle", naming BreakingNESWiki and Fiskbit's tests. Both were read; nesdev's DMA page gives the 3-extra-read worked example but never says what selects 1, and the Fiskbit thread is open research ("I'm pretty baffled about what could be causing the difference in our test results"). **The ROM's own source settled it in four lines.** Its `end:` routine counts how many reads it takes the pad to return 1 — so `08` means no extra read, `07` means exactly one, and the expected `08 08 07 08 08` says only ONE of five iterations collides at all. **It is measuring shifted BITS; nesdev's "1 or 3 extra reads" is measuring bus cycles.** Both statements are true simultaneously, which is why the two never reconciled. **MECHANISM:** a standard pad's shift register is clocked by the **edge** of the read strobe. The three back-to-back `$4016` reads a DMC halt puts on the bus (halt, dummy, alignment) hold one strobe continuously asserted — one rising edge, so one extra bit; the DMA's own get (`$C000`) breaks the run and the CPU's resumed read supplies the second edge. This yields exactly one extra bit for **both** alignments, which is precisely why the answer never depended on get/put parity — the thing W2-01b had tried and the ticket explicitly forbade retrying. **TWO MODELS MEASURED AGAINST EACH OTHER, not argued:** the competing model (the halt cycle is the CPU's own read, so only later no-op cycles repeat it) gives `08 08 06 08 08` — two extra bits, still wrong — **and** regresses `dma_2007_read` off its documented CRC `5E3DF9C4` to `159A7A8F`. A discriminating experiment, so the choice is evidence rather than preference. Implemented entirely in `system/mod.rs`, which is why it fit the declared write scope: a contiguous read returns the bit the port **last drove** — deliberately *not* `Controller::peek_bit`, which reports the bit the next clock would present. **Suppression is disabled while the strobe is HIGH** (the pad is then continuously reloading from live buttons, not shifting) — applying it there broke `strobe_held_high_continuously_reloads_from_live_buttons`, caught by that test rather than by review. **FIVE CONTROLLER UNIT TESTS WERE READING `$4016` ON CONSECUTIVE CYCLES** — a pattern no instruction sequence can produce (`LDA $4016` is four cycles) and which only a DMC halt creates. They now read the way software does, and the contiguous case gets its own test asserting **both** halves (contiguous holds, spaced advances) so an engine that simply stopped shifting cannot pass it. Save state: both new fields join the `CPU_` chunk's bus half (→ version 2 via the per-tag registry); two `rf-state` tests hardcoded `2` as "a version this build does not expect" and silently became no-ops the moment `CPU_` reached 2, so they now derive it as current+1. Gate: fmt 0 · clippy 0 · test 0 (**947 passed / 0 failed / 8 ignored**) · arch 0 · plan 0 · traceability 0 · evidence 0 · local-gate 0 — **apu_test 8/8, nestest 8991/8991 byte-exact, nes6502 2,550,000/2,550,000**, which was criterion 3 and the real risk since a DMA-timing change moves every downstream cycle count. Both `#[ignore]`d 5-minute replay goldens re-run under `--release` and **unmoved** (games read the pad spaced, so the edge model never reaches them). Scope amended (vetoable, recorded): `crates/rf-nes/src/system/**`, `crates/rf-state/**`.

2026-08-17 W2-01d done (amended) — **`double_2007_read` lands on `22 44 55 66 77` / CRC `85CFD627`, the FIRST of the four variants its source header documents. `dmc_dma_during_read4` is 5/5 and WAVE 2 IS COMPLETE (26/26).** The ROM's source explains what it is doing: `lda $20F7,x` with `x = $10` gives `$20F7 + $10 = $2107`, which **crosses a page**, so the 6502 issues its dummy read at the wrong address (`$2007`) and then the real read at `$2107` — which also mirrors to `$2007`. Two `$2007` reads on back-to-back CPU cycles. The `x = $00` case does not cross, reads once, and is the control line. **MECHANISM:** the second of the two reads reports the value the first already presented — the PPU cannot drive a fresh byte one cycle later — while the read buffer and `v` still advance twice. That is precisely the difference between this crate's old `33 44 55 66 77` (both reads counted) and the accepted `22 44 55 66 77` (same internal progress, one stale value out). **THE SAME SHAPE AS W2-01c, ONE DAY APART, AND WORTH GENERALISING CAREFULLY:** both were a second access on a back-to-back cycle reporting a held value rather than a fresh one — the same *class* of bug, a device that cannot respond twice in consecutive cycles. But the controller case suppresses the shift while this one suppresses only the reported value and lets the side effects run. A third instance should not be assumed to hold the same half. Implemented in `ppu/**` only, as the write scope required, by keying off `Ppu::dot_clock` rather than the bus's `master_cycle`: `NesBus::read` performs the register read *before* ticking that cycle's three dots, so two reads on consecutive CPU cycles are exactly three dots apart — no bus-layer plumbing needed. `PPU_` moved to version 3 (it reached 2 in W2-19) since the latch is real state: dropping it would let a restored machine return a fresh byte where the saved one returned a stale one. Gate: fmt 0 · clippy 0 · test 0 (**947 passed / 0 failed / 8 ignored**) · arch 0 · plan 0 · traceability 0 · evidence 0 · local-gate 0 — criterion 2 in full: **ppu_vbl_nmi 10/10, sprite_hit_tests 11/11, nestest 8991/8991 byte-exact**, the in-crate read_buffer suite and both golden frames green, accuracy table 31 rows. Both `#[ignore]`d 5-minute replay goldens re-run under `--release` and **unmoved**. Scope amended (vetoable, recorded): `crates/rf-state/**`.

2026-08-17 W3-07 done (amended, split) — **The accuracy-vs-compatibility diff is real, wired into nightly, and fails in BOTH directions.** SPLIT ON BRAD'S RULING: the ticket bundled the diff with a **PPU catch-up scheduler**, and that is not an increment on this architecture — it is a scheduler redesign landing on every accuracy gate this session just took green. Correct catch-up needs NMI and A12 edge **prediction**, because three separate things observe PPU state at **dot** granularity on every cycle: `CountingBus::sample` polls `nmi_line()` after every bus op *and* W1-05c's `ppu_vbl_nmi` 10/10 depends on `nmi_level_latch` being snapshotted per dot (its own doc records a whole-cycle version measuring exactly 2 dots too wide); `tick_ppu_dot` drains A12 edges into the mapper every dot for `mmc3_irq_tests`; and W2-19's decay ageing plus W2-01d's `$2007` latch now key off dot counts. Filed **W3-07b** carrying that analysis so nobody rediscovers it. **THE SECOND PATH IS §5's "Open-bus modeling: full | simplified"**, which is the one §5 switch this crate can offer *both* sides of — W2-19 built the full model (the PPU's decay register with per-bit ageing) and "simplified" is what this crate did before it. The obvious alternative, "OAM decay: emulated | off", is unavailable: this crate does not emulate OAM decay at all, so only one side exists and a diff would compare a path against itself — the exact vacuity the ticket's own note warned about. **THE ACCEPTANCE INVERTS THE USUAL INSTINCT, deliberately.** §5: *"divergences must be test-suite-visible, or the switch doesn't exist."* So `mode_diff` fails on an **undeclared** divergence *and* on a **declared divergence that stops happening** — because a run where both configs agree everywhere means the switch has become a no-op, and green would be indistinguishable from correct. That is the direct analog of `tier_b_suites`' stale-waiver rule. **NON-VACUITY PROVEN IN BOTH DIRECTIONS** against the real suite, the way W2-05's `apu_mixer` mutation was: (1) break the compat path somewhere undeclared → a second ROM diverges, `UNDECLARED DIVERGENCE`, **exit 1**; (2) make the switch a no-op → **0 of 52** diverge, `STALE DECLARATION`, **exit 1**; baseline → 1 divergence, **exit 0**. Both directions are also unit-tested with synthetic data so they run without any fetched ROM (CI has none, NFR-006). Comparison key is the verdict **and** its message: two runs that both fail but at *different* sub-tests have diverged, and folding them together would hide the very class of difference this exists to surface. `accuracy_mode` is deliberately not serialized into `PPU_`, for the same reason `event_mask` is not — it is caller configuration, and restoring it from a file would let a state saved in Compatibility drag a session out of Accuracy, which law 6 exists to prevent. Honest about what the switch buys: **simplicity, not measurable speed** (ageing eight bits once per frame is not a hot path); §5's column is "full | simplified", not fast/slow. Gate: fmt 0 · clippy 0 · test 0 (**952 passed / 0 failed / 8 ignored**) · arch 0 · plan 0 · traceability 0 · mode-diff 0 (52 compared, 1 declared divergence, 29 not runnable/fetched). Scope amended (vetoable, recorded): `.github/workflows/nightly.yml`.

2026-08-17 W3-01a done — **The criterion that stalled W3-01 twice at a 600s watchdog now passes in ~50-120 MICROSECONDS**, and it did not hang. Every GPU run was executed under an explicit external watchdog (background PID + bounded poll loop + kill) rather than trusting any built-in timeout, because that is exactly what the two previous stalls cost. **THE KEY FACT, and why the earlier attempts had nothing to branch on:** wgpu reports validation errors **out-of-band**. A shader that fails to compile does *not* return `Err` from `create_shader_module` — it reaches the device's uncaptured-error handler, whose default behaviour is to **panic the process**. So FR-REND-007 ("renderer failures shall fall back to the original pipeline, never abort emulation") is literally unimplementable until those are captured: `fallback::guarded` wraps GPU work in a `wgpu::ErrorScope` and turns a captured validation error into an `Err`. That seam *is* the ticket. **HANG AVOIDED BY VERIFICATION, NOT BY HOPE:** the module awaits exactly ONE future and it is already resolved when created — checked against the vendored wgpu-29.0.4 source rather than assumed (`backend/wgpu_core.rs`'s `pop_error_scope` ends `Box::pin(ready(scope.error))`, i.e. `std::future::ready`, `Poll::Ready` on first poll, needing no `device.poll` to progress; wgpu's own doc on `ErrorScopeGuard::pop` agrees in prose). **`Device::set_device_lost_callback` is deliberately not used anywhere in this crate** — it is the one API whose contract permits never firing, and it is precisely what the acceptance criterion names. **SCOPE WIDENED BEYOND A BOOLEAN, deliberately:** the first cut returned `Failed` (no pixels) on device loss, which satisfies "never abort emulation" and *fails* criterion 1's "falls back to the **original pipeline**". Device loss is recoverable on every backend this targets — driver reset, GPU switch, suspend — so `FallbackRenderer` **recreates** the device and retries once on the original pipeline, reporting `RecoveredOnOriginal`. "No picture, forever" would have met the letter of the requirement and none of its intent. Also added because a real caller needs it: a **sticky shader-disable** — a chain that failed to compile will not start compiling, and retrying it 60 times a second pays the failure cost forever. **THE TESTS INJECT REAL FAILURES** (criterion 2): device loss via `Device::destroy()`, shader failure via WGSL that genuinely does not compile — a naga *validation* error (calling a nonexistent function) rather than a parse error, since that is the likelier shape for a real third-party shader — fed through `try_enable_shader`, the production path a user-selected shader will arrive by when W3-02a lands. Nothing is compiled out, no GPU is stubbed, and each test **first asserts the enhanced path works on the same objects**, so a fallback that was always taken would fail rather than pass; the compile test also asserts a *valid* shader still compiles through the same guarded path, so it cannot pass by rejecting everything. Gate: fmt 0 · clippy 0 · test 0 (**957 passed / 0 failed / 8 ignored**) · arch 0 · plan 0.

2026-08-17 W3-02a done — **CRT-class, LCD-grid-style and xBR-class shaders shipped, and the licensing question was raised BEFORE writing a line rather than interpreted quietly.** G-42's clean-room test is that the WGSL author "must not have the GPL/unlicensed libretro sources open". That test was written for a human and does **not** mean the same thing for an LLM author which may have been *trained* on those sources — so it was put to Brad as a ruling, with three options, instead of being read favourably. **Brad ruled: write all three, document provenance in full.** So every WGSL file opens with a PROVENANCE block that **derives** each term from stated reasoning a reviewer can check line by line — gaussian beam profile `exp(-(d/sigma)^2)`, three-phase aperture mask, gamma decode/encode round-trip for the CRT; cell-edge distance with a smoothstep shoulder plus subpixel stripes keyed *within* the cell for the LCD; one diagonal-edge comparison with a Rec. 601 luma-weighted distance for the upscaler — rather than asserting an unverifiable "sources closed". Each manifest's `authorship` carries the caveat verbatim, so a human licence review knows exactly what to audit. **THE UPSCALER, the G-42-critical one:** `basis` names Hyllian's xBR (MIT) as the permitted family and **explicitly rules out xBRZ (Zenju, GPL-3.0) and libretro GPL ports**. It is also not a transcription of Hyllian's MIT xBR — MIT would have *permitted* a credited port, but a port is not what this is, and claiming one would misstate the provenance in the other direction. The implementation is deliberately **simpler** than real xBR (one 2×2 comparison versus a larger neighbourhood and a multi-level weighted rule table), so "-class" is accurate rather than modest. **TOLERANCE FINALLY EARNED A NONZERO THRESHOLD — and only where measurement justified it.** Calibration on Metal: crt max channel delta **1** (0.0145% mismatched at delta 0), lcd-grid max channel delta **1** (14.68% at delta 0), xbr max channel delta **0** (0.00%). So crt and lcd-grid ship `channel_delta: 1` — this crate's first nonzero threshold, exactly what the brief predicted — with `max_mismatch_fraction` still 0.0, because at delta 1 *zero* pixels mismatch and the threshold does all its work where the noise actually is (`pow` and `smoothstep` evaluating differently on GPU and CPU). **xBR keeps `channel_delta: 0` deliberately**: it came back **byte-exact**, its arithmetic being comparisons plus one `mix(_, _, 0.5)` with no transcendental, and giving it an unearned allowance is precisely the vacuity W3-01b refused when it shipped nearest at 0. **Mutation-verified through the real GPU pass**, per the brief's "a threshold that passes a visibly wrong render is worse than no test": each tolerance is checked against a *different* shader rendered in its place and rejects it with max channel deltas of **131, 64 and 252** against thresholds of 1, 1 and 0. What can be mechanised is (`every_shader_manifest_records_its_provenance` asserts licence, substantive authorship, the basis naming Hyllian/MIT *and* ruling out xBRZ/GPL/libretro, the "-class" label, and the LLM caveat on all three); the rest stays review-enforced, which is the honest status since `cargo deny` will never look inside a `.wgsl`. Gate: fmt 0 · clippy 0 · test 0 (**960 passed / 0 failed / 9 ignored**) · arch 0 · plan 0.

2026-08-17 W3-03a done — **A closed debug window no longer costs anything on the frame path.** `CoreCommand::SetLayerExtraction(bool)`, off by default; `FanoutSink.layers` is now `Option<&mut LayeredFrame>` so the BG/sprite split is not performed at all when off, and `FrameMsg`'s two ~240 KB clones are skipped with it. The ticket pointed at `SetSpriteOverlay` as the shape to copy; I copied **`SetEventMask`** instead, because it is the same *principle* one layer over rather than merely the same plumbing — DEBUGGER.md §6's "closed panels register no event subscriptions". **MEASURED THROUGH THE REAL CORE THREAD, and reported in full rather than cherry-picked.** Paced (existing `frame_bundle_perf` harness): **60.10 fps debug, 60.06 release** against NTSC's 60.0988 Hz — 1.000×, unchanged, which is the half that had to *not* move. Unpaced headroom needed a new measurement, because paced throughput is capped at 60 Hz by design and both configurations sit at the cap, so the saving is structurally invisible there; the new test drives `StepFrame`, which produces a frame on demand with no pacer wait and is therefore the real per-frame **work** cost. **All four runs: debug +7.4% (19.687 → 18.225 ms/frame, 1.462 ms saved); release −0.5%, +11.8%, +6.8%.** The first release run showed *no* saving, which is why it was re-run rather than reported — on a shared machine this carries real variance and one run is not a result. The saving is genuine (three of four positive, median ~7%) but noisy, and that is the honest characterisation rather than "measurably improves" full stop. **The assertion is deliberately the weak one** — extraction-off must not be more than 5% *slower* — precisely because of that variance; a strict "must be faster" would have failed the −0.5% run and been quietly loosened later, which is how a perf gate becomes decoration. The printed numbers are for a human; the assertion catches only the failure mode that matters (a toggle whose branch costs more than the work it removes). **Two tests that fail in opposite directions** make the gate non-vacuous: the pre-existing content test now sends `SetLayerExtraction(true)` first and proves ON still delivers real layer content; the new `layer_extraction_is_off_until_asked_for` proves OFF sends no layer bytes while the main frame still arrives. **Reload hazard handled**, with a documented precedent for exactly it: a fresh core thread starts off, so an already-open Layers window across a ROM reload would silently never extract — `app.rs` re-asserts on load, beside the sprite-overlay re-send and for the same reason `event_subscription_active` is reset there. W3-03's own reasoning was **reversed deliberately, with its comment updated rather than deleted**: keeping textures current regardless of the checkbox was cheap on the UI side and avoided a stale-image flash — both true — but left the core thread paying forever, and the flash is bounded at one frame (≤16.6 ms), under a human's flicker threshold. The UI now keys off whether layer bytes actually arrived rather than its own copy of `show_layers`, so the two cannot disagree during the one frame a command is in flight. Gate: fmt 0 · clippy 0 · test 0 (**961 passed / 0 failed / 10 ignored**) · arch 0 · plan 0.

2026-08-18 W3-04 done — **Side-by-side compare + screenshot, and the real design work was finding a pair of buffers that are genuinely the same frame.** The shell had no second same-geometry buffer: the ultrawide/enhanced camera is a *different size*, and scaling one into the other would have meant inventing a policy this ticket has no business guessing at. The pair that does exist: the **enhanced** half is what the shell already displays (`FrameBuffer::overlay_scanline` paints the enhancement over the accuracy frame), and the **original** half is `FrameBundle::video`, whose own doc says *"always the accuracy-exact stream: assembled from `video_scanline` only, never `overlay_scanline`"*. One frame, two renderings, identical 256×240 geometry, read inside a single `pump_core_events` call under the ordering comment that already establishes bundle-before-frame. **So FR-REND-005's "synced frame" is structural rather than maintained** — there is no code path that can pair an original from frame N with an enhanced from N-1. If the geometries ever disagree the pair is *dropped* rather than composed misaligned. **The split composes a buffer rather than clipping two draws**, which is what a UI toolkit would do: composing is what lets one function answer both acceptance criteria, so what is on screen and what a capture contains cannot disagree, and it makes the divider testable by reading pixels instead of driving a UI. **PNG WITHOUT A DEPENDENCY.** There is no image codec in this workspace and no TECH_STACK row for one, so adding `png`/`image` would have been a TECH_STACK decision with an NFR-011 licence review attached — a different ticket's work. Instead: zlib permits **stored** (uncompressed) deflate blocks (RFC 1951 §3.2.4), so a conformant PNG needs only CRC-32 and Adler-32, both implemented from their specifications and checked against their published test vectors (`0xCBF43926` for "123456789", `0x11E60398` for "Wikipedia"). **Honest trade, stated in the module doc and RENDERER §6:** files are roughly raw-RGBA sized (~245 KB for a 256×240 frame vs ~10-40 KB compressed) — fine for a deliberate screenshot, *wrong* for anything per-frame, so §6's Phase-8 video capture must not be built on it. **Verified with independent decoders**, not only its own round-trip: `file` reports "PNG image data, 64 x 40, 8-bit/color RGBA, non-interlaced", macOS `sips` decodes it, and Python's `zlib.decompress` inflates the IDAT to exactly the expected byte count with every chunk CRC validating; the in-crate test additionally hand-decodes the stored-block stream at a size that **spans more than one block** (>65535 raw bytes), the boundary a single-block implementation silently gets wrong. **Cost gated, following W3-03a from the day before:** buffers are cloned only while compare is on or for the single frame a screenshot is pending — re-adding an unconditional per-frame clone for an off-by-default view would have undone that ticket immediately, which is also why the screenshot defers to the next frame. **Two files, not one composed image**, because FR-FE-005 says "separately" and because a composed split is reproducible from the halves while neither half is recoverable from a split; the test asserts the two PNGs **differ**, since identical bytes would mean one buffer was written twice and a fixture using one buffer for both would have passed. Gate: fmt 0 · clippy 0 · test 0 (**972 passed / 0 failed / 10 ignored**) · arch 0 · plan 0 · traceability 0.

2026-08-18 W3-05c done — **The trust ladder is now a general mechanism, which is what the ticket asked for and what D-004 actually is.** `rf_enhance::trust` knows *nothing* about anti-flicker: a heuristic is a string id, so the stitcher's scene-cut detection and the profile decoders inherit the ladder for free when they arrive. **THE ONE RULE THAT CARRIES THE WEIGHT — advisory does not act.** FR-ENH-011 defines shadow as "detect + record, never act" and advisory as "badge suggests"; a suggestion is a UI event, not a change to the emulation. That is the distinction most likely to be quietly got wrong later, which is why `should_act` is a *single function every call site must go through* rather than a `match` each writes for itself, and why the test asserts all three rungs rather than the two obvious ones. **AUTO-REOPEN IS A QUERY, NOT A BACKGROUND JOB** (FR-ENH-012): a suppression records the scene context it was granted in, and `is_suppressed` compares against the scene being asked about — so it stops applying the moment the trigger fires elsewhere, with nothing to remember to run. The reasoning is in the module doc: a user silencing a warning on one screen has said something about *that screen*, and treating it as a statement about the whole game is how a safety heuristic becomes decorative. **FAILING TOWARD LESS TRUST, everywhere it could go either way:** an unknown trust level reads as Shadow rather than erroring (a file from a newer build must not stop a game loading), and a stored suppression with no justification is **dropped**, which reopens the heuristic — honouring a malformed file would be the unsafe direction. **PERSISTED THROUGH THE EXISTING PER-GAME STORE**, which is exactly why this depended on W2-07: `game_settings.rs` is already keyed by normalized ROM hash and already preserves keys it does not understand, so a second persistence path inside rf-enhance would have been the duplicate abstraction the ticket's own note warns against. An untouched game writes **no trust key at all** — "fresh install all-shadow" stays a guarantee of the code (`TrustState`'s `Default`) rather than something the file asserts, so it cannot rot as heuristics are added. **NO TELEMETRY, STRUCTURALLY** (NFR-005): the module has no I/O, no clock and no network dependency of any kind — the report card is an in-memory `Vec` it never flushes anywhere, and persistence is the caller's job. There is nowhere for it to leak to even by accident, which is a stronger statement than "we do not send it". Surfaced in a Heuristics menu (ladder radios persisted immediately, any suppression shown with its justification and scene, plus the report card); the heuristic *name list* lives in the shell, not the mechanism, which is what keeps the mechanism general. Out of scope and flagged rather than absorbed: FR-ENH-013's red-fixture-must-fire-in-CI is a separate FR verified by rf-harness. Gate: fmt 0 · clippy 0 · test 0 (**984 passed / 0 failed / 10 ignored**) · arch 0 · plan 0 · traceability 0.

2026-08-18 W3-06 done — **3-OS build matrix (ubuntu/macos/windows) with per-OS artifacts, plus the golden-frame GPU suite as its own named Linux step.** **What is verified locally and what is not, stated plainly, because this is a CI ticket and I cannot make GitHub run.** VERIFIED: `actionlint` passes on both workflow files — a real validator (action versions, expression syntax, matrix references, runner labels), not merely a YAML parse; and `cargo build --release -p retroforge --features audio,gamepad` compiles and links on macOS, landing at exactly the path the job uploads (13.8 MB, `target/release/retroforge`). **NOT VERIFIED: that the jobs are green** — the first CI run is what proves that, the same class of claim RENDERER §7 already records about llvmpipe ("CI's first green run is what turns 'should be identical' into 'is identical'"). **A separate job rather than a matrix over `gate`**, and the cost reasoning matters: fmt/clippy/arch/validators/licence/determinism are OS-*independent* — their answers cannot differ by platform — so matrixing them would triple CI time to re-derive the same result twice. What genuinely varies per OS is whether the thing **compiles and links**, which is what this job proves. `fail-fast` is off: "Windows is broken" and "Windows and macOS are broken" are different findings, and fail-fast reports them identically. **Builds with `--features audio,gamepad`, not the CI-default set, and that is the point** — those features are off by default so `cargo test --workspace` needs no ALSA headers, which also means cpal and gilrs, the two most platform-specific dependency trees in the workspace, are otherwise compiled on *no* platform in CI. A build artifact a human is meant to run had better have sound and controllers. **Criterion 3 is its own named step** rather than buried inside `cargo test --workspace`: it costs almost nothing (already compiled, cached) and buys a green/red check a human can point at, plus `--nocapture` so the log records *which* adapter answered — and it cannot degrade to a silent skip, because `gpu_or_skip` panics rather than skipping when `CI` is set. **DELIBERATE SCOPE LIMIT, FLAGGED NOT PAPERED OVER:** the build matrix does *not* run the workspace suite on macOS/Windows. `gpu_or_skip`'s CI-panic exists so a Linux run cannot silently lose GPU coverage, so running those tests there would gate this job on the mac/win runners exposing a usable adapter — which this ticket did not verify and a *build* job should not depend on. Letting them skip cleanly per-job needs a crate-side CI-strictness signal narrower than "is CI", outside this ticket's `.github/**` write scope. **Residual gap, real and worth a follow-up:** runtime behaviour on macOS/Windows (path handling, line endings) remains untested by CI. Criterion 1 says "build jobs green", and build is what this delivers. Gate: fmt 0 · clippy 0 · test 0 (984 passing, unchanged — a `.github/**`-only ticket) · arch 0 · plan 0 · traceability 0 · actionlint 0.

2026-08-18 W4-02a done — **FR-PROF-003 is enforced; the orphaned requirement now has its enforcing half.** `ProfileError::MapEntryMissingSource { table, index, label }` fails any profile whose `memory_map`/`rom_map` entry lacks a `source`, checked in declaration order so the *first* offending row is reported — someone fixing a profile wants the top of the list, not an arbitrary member of it. **It names the label, not just the index**, and the test asserts both the error variant *and* the rendered `Display` string: an index alone is a poor thing to hand someone editing a forty-row memory map by hand, and an error type carrying the label is no use if `Display` drops it. **A blank source is not a citation** — `source = ""` and `source = "   "` both fail; without that the requirement would be satisfiable by an empty string and the provenance rule would be decorative. **CRITERION 2 PROVEN BY MUTATION, not by tests passing.** The shipped profiles already cited sources, so `example_profiles.rs` passed both *before* and *after* this change — which proves nothing on its own. Removing one `source` line from `profiles/nes/rf-scroller-demo/profile.toml` makes those existing tests fail with exactly `MapEntryMissingSource { table: "memory_map", index: 0, label: "player_x" }`, then restored byte-identical. That is what turns "exercised by real data rather than only by a negative test" into a claim rather than a hope. **The spec's own example failed the spec** (criterion 3): GAME_PROFILES.md §2's `rom_map` example omitted `source` entirely, so anyone implementing from it would have produced an invalid profile. Fixed, and the rule is now stated once beside the tables it governs rather than living only in the SRS — including *why* it exists: D-005's deny-by-default community intake requires provenance, and an unenforced `source` lets a profile assert a RAM map with no stated origin. The schema doc was corrected too: `source` stays `Option<String>`, but it is Option so the failure is the loader's own named error rather than serde's generic "missing field", which would point at a line number and leave the reader to work out which entry it meant. Gate: fmt 0 · clippy 0 · test 0 (**988 passed / 0 failed / 10 ignored**) · arch 0 · plan 0 · traceability 0.

2026-08-18 W4-04 done — **Lua script host, and the sandbox was built and tested FIRST because every other criterion is decorative if a script can reach `io.open`.** **PROBED, NOT ASSUMED — and the probe found two real holes.** With a minimal `StdLib` (TABLE|STRING|MATH|UTF8), `io`/`os`/`package`/`require`/`debug`/`loadstring`/`coroutine` are correctly **absent** — but **`dofile`, `loadfile` and `load` are still present**, because Lua's base library is always loaded and has no `StdLib` bit of its own. `dofile` and `loadfile` *read files*. All three are now removed explicitly, via a `pub` list an auditor can read rather than infer. **The test asserts absence, not refusal:** a binding that does not exist cannot be reached by a cleverer call — paired with an anti-vacuity test proving the sandbox is not simply empty (string/math/table/utf8/pcall/print remain and a real computation runs). **A denied capability means the function is ABSENT**, so a denied call is Lua's own nil-call error pointing at the author's line rather than a runtime refusal they could catch and ignore; both directions asserted, so "the gate works" and "nothing is ever bound" cannot look the same. **Error containment is in the signature** (FR-PLUG-004): `on_frame` returns unit, never `Result` — "script fault pauses script not emulator" means a fault is a *state change*, not an error a caller might propagate into the frame loop. **Throttling tested in both directions** (FR-PLUG-005) — engages over budget *and releases* when the script recovers; testing only the engage half would pass on a one-way punishment. My first assertion there was off by one and the **code was right** ("every 4th frame" is three skips then a call), so I corrected the test rather than the behaviour. **Path containment** (NFR-010/D-006) canonicalizes both sides then compares, the same shape `retroforge::library` uses; a not-yet-existing file resolves via its *parent*, so the capability stays usable while every symlink and `..` on the way there is still caught — tested with a real symlink escape, plain `..` traversal, the no-capability case, **and a baseline in-dir path that must succeed**, without which the test would pass on an implementation that refused everything. **The ledger is the gate, not a log beside one:** `record` returns whether the write may proceed, so check and record are the same call. **`write_memory` is declarable and ledgered but the write itself is refused** — PLUGINS.md §2 requires the ledger also be recorded in save states (PROF/ENHC chunks) and the `ENHC` chunk does not exist; shipping it half-wired would be worse than shipping it honest. **The shipped example is executed, not just written:** the test loads the real `plugin.toml`/`main.lua`, runs 601 frames, and asserts the script neither faults nor throttles *and* that its own `frame % 600` print branch was reached — otherwise it would only prove the file parses. Scope amended (vetoable, recorded): `crates/rf-debugger/**` for one additive `DebugTab::LuaConsole`; `LAYOUT_FORMAT_VERSION` deliberately does not move. **Build-time risk named:** mlua's `vendored` feature compiles Lua 5.4 from C, making a C toolchain a build-time dependency on all three platforms — W3-06's matrix (itself never yet run) is where that first gets exercised. Honest gaps are in PLUGIN_AUTHORING.md's own "Known gaps" section: `rf.mem.read_u8` is gated but returns 0, `rf.gui.*` validates but does not reach the overlay path, and `replace_layers`/`input_bindings`/WASM are not implemented — the *gates* are real and tested; the data behind two of them is not yet. Gate: fmt 0 · clippy 0 · test 0 (**1009 passed / 0 failed / 10 ignored**) · arch 0 · plan 0 · traceability 0 · licences ok.

2026-08-18 W4-05 done — **Five mode presets, per-game enhancement toggles, the honesty badge, and the Enhance workspace.** **FR-MODE-003 is a property of the DEFAULT, not a check:** `Mode::enhancement_active()` is asked once, in one place, rather than re-derived by every caller — and the test that carries the requirement asserts a settings file with *every* feature flag set still runs nothing in Accuracy. "Enhancement never on silently" has to survive a file that says otherwise, or it is a UI convention rather than a guarantee. An unrecognised mode name (older file, typo, newer build) resolves to Accuracy, so enhancement is never on because a name failed to parse. **Research/Debug deliberately does not enable enhancement** — §4 says "enhancement optional", meaning not on by itself; a debugging mode that quietly changed the picture would defeat its own purpose, and that is asserted rather than left implicit because "everything exposed" reads like it should include enhancements. **The badge counts EFFECTIVE features, not enabled ones.** A badge reading "Enhanced ⚡(4)" while two of those cannot run without a profile is exactly the dishonesty FRONTEND_UI.md §1's badge exists to prevent — so `effective() = enabled AND available`, asked once. Enhanced without a profile reads (2); Game-Aware with one reads (4); Game-Aware *without* one falls back to (2). **The two unavailable reasons are distinguishable**, which is why `Availability` is returned rather than a bool: "turn on Enhanced" and "load a profile" are different user actions, and someone told only "unavailable" cannot tell which they need. **Unavailable rows are shown disabled and explained, never hidden** — §3.3's honesty contract; hiding them is the same lie by omission the badge prevents, since a user who cannot see that full-level view *needs* a profile concludes the emulator lacks the feature. **Hold-to-peek is held, not toggled**, and is applied at the view-selection site rather than by mutating `self.camera`, so releasing restores whatever the user had chosen without this having to remember it. **The ladder chip shows suppression, not just the rung** — a heuristic nominally "active" but suppressed in the current scene is *not* acting (reuses W3-05c's `TrustLadder` rather than a second model). Empty states say so everywhere ("No enhancements active — this is the unmodified emulation", "no profile matched this ROM's normalized hash", "(none declared)"), because an empty panel reads as a broken control. The profile inspector shows unmet capabilities **unchecked rather than omitted** and the precedence chain in §4's order, with the order itself asserted. **`profile_matched` is currently always false** — no profile loader is wired into the shell yet — and the inspector *says* no profile matched rather than implying one did; that gap belongs to whichever ticket wires W4-02's loader in. **Unverified, stated plainly:** the visual layout is checked by nothing. Every string and every enable/disable decision comes from `crate::enhance_ui` and is tested headlessly (8 tests); the egui layer only paints them, so what is asserted is what the panel *says*, not how it looks. Gate: fmt 0 · clippy 0 · test 0 (**1020 passed / 0 failed / 10 ignored**) · arch 0 · plan 0 · traceability 0.

2026-08-18 W4-06c done — **OAM diff panel: what moved since last frame, and what the 8-per-scanline limit dropped.** **The dropped set is derived from `scanline_occupancy`, not re-scanned**, so the diff panel and W4-06a's occupancy bar can never disagree about which sprites were on a line — the dropped set is *by construction* the tail of the same list, in the same ascending-slot evaluation order hardware uses. Re-implementing the scan would have been the obvious way to introduce a second, subtly different answer. **Each field is detected separately** (y/x/tile/attrs) rather than a single "something changed" bool, and the attribute byte routes palette, priority *and* both flips into one flag — tested across all four bits, because a diff that missed the attribute byte would hide flip and palette changes entirely while looking like it worked. **The 8-limit boundary is asserted from both sides:** nine sprites on a line reports exactly slot 8 (the *ninth* in evaluation order, not an arbitrary one), eight reports none — so an off-by-one cannot pass; and an empty scanline drops nothing, the common case a buggy implementation would still look fine on during a busy frame. **READ-ONLY BY CONSTRUCTION, not by discipline** (criterion 2): both OAM snapshots arrive as copies the frame *already carried*, so the panel has no path to the core at all and cannot perturb state even by accident — W3-05a's named hazard class (an enhancement silently clocking MMC3's A12 counter, invisible to pixel comparison). Verified rather than asserted: `mode_invariant_corpus` 6/6 and `sprite_overlay_mode_invariant` 3/3 run explicitly and stay green. **Both snapshots are the PPU's own OAM, never the CPU-side shadow at `$0200`** — W2-10a's gem defect was exactly those two disagreeing when an OAM DMA straddled the dots-257-320 `OAMADDR` reset window, and a panel reading the shadow would have shown a picture the PPU never had. Recorded in the function doc so a future edit cannot quietly switch sources. **The 256-byte per-frame cost is deliberately NOT gated** behind the panel being open, unlike W3-03a's layer buffers — and the contrast is written down: 256 bytes is nothing next to the ~245 KB frame it arrives with, whereas two 240 KB clones were worth a `CoreCommand` round-trip. Gating on principle would have added a command path for a rounding error. **Honest limitation, in the panel text itself:** the drop analysis assumes 8×8 sprites, because this panel has no PPUCTRL access of its own (the point of being a read-only consumer) — so the UI says "(assumes 8x8)" rather than letting a reader assume otherwise. Gate: fmt 0 · clippy 0 · test 0 (**1025 passed / 0 failed / 10 ignored**) · arch 0 · plan 0.

2026-08-18 W4-06d done — **The nametable and palette viewers have live data; W4-06a's honest "no live data" placeholders are gone because the gap they described is closed.** `NesBus::vram()`/`palette()` mirror `NesBus::oam()` exactly — plain borrows, forwarded through `EmuStepper` and carried on `FrameMsg` like OAM. **Non-observing is STRUCTURAL, not discipline:** a borrow cannot have a side effect, so the guarantee cannot be lost by a future edit the way a hand-written peek path could. The distinction rf-nes already draws deliberately (`mem_read` observes and ticks the MMC3 A12 filter; `chr_peek` does not) is what makes this load-bearing rather than a nicety — a debug viewer repaints **continuously**, so an observing accessor would perturb IRQ timing on every frame a panel is open, invisibly to any pixel comparison. **Tested in both directions, not asserted.** Criterion 2: a test writes known bytes through the **real `$2006`/`$2007` register path** — the path a game uses, exercising the auto-increment on the way — and reads them back through the accessors, so an accessor wired to the wrong buffer fails; plus an anti-vacuity check that an unwritten address stays clear, so it cannot pass because everything happens to read back as the last value written. Criterion 3: 100 repeated accessor reads leave `master_cycle` and the open-bus latch (via `peek`, the side-effect-free trace-logger read) unchanged, and both mode-invariant suites stay green. **Palette is returned RAW, unmirrored** — a deliberate debugger decision, not an omission: the PPU applies `$3F10/$14/$18/$1C` → `$3F00/$04/$08/$0C` backdrop mirroring on read, but a difference between what is *stored* and what *renders* is exactly what a palette viewer exists to reveal. **Honest limitation kept visible:** the nametable viewer shows nametable 0 only; `$2400`/`$2800`/`$2C00` are mirrors depending on cartridge mirroring, which it does not resolve — stated in the panel rather than implied by showing one grid and calling it "the nametable". **The larger gap this ticket deliberately did not close, restated because it is still true:** `EmulatorCore::state_view` has **no production implementer** — rf-nes does not implement `EmulatorCore` at all, so `StateView` remains a complete contract with no producer. Two accessors were the right size for unblocking the viewers; implementing `EmulatorCore` for rf-nes is a much larger piece of work that deserves its own ticket informed by which consumers actually need it. Gate: fmt 0 · clippy 0 · test 0 (**1027 passed / 0 failed / 10 ignored**) · arch 0 · plan 0.

2026-08-18 W4-06e done — **Breakpoint engine + execution control, and the ticket's first job was choosing a seam.** **ROUTE (a) chosen deliberately:** the shell drives `cpu.step(bus)` per instruction and checks at boundaries. The deciding fact is what criterion 1 *actually lists* — "PC exec, value-conditional, scanline/dot position, IRQ/mapper events" — every one of which is answerable at an instruction boundary. A value-**conditional** breakpoint tests what memory *holds* when the check runs; it is not a write-watch. So route (b)'s only real advantage (seeing individual bus writes) buys nothing here, while its cost is permanent: debugger concerns compiled into the core, on the hot path of every instruction of every session. Route (a) also keeps `rf-debugger` core-free and UI-free. **What route (a) cannot do, stated up front rather than discovered later:** a true WATCHPOINT ("break when value V is *written* to address A") needs mid-instruction bus visibility, because a write overwritten within the same instruction is invisible at the boundary — and snapshot-diffing between steps would be O(memory) per instruction *and still miss that case*, so it is not a workaround. Write-watchpoints are not in criterion 1's list and are not built; `CoreEvent::WatchpointHit` remains a defined event with **no producer**, worth its own ticket. (W4-06b's *title* said "watchpoints" but its acceptance never did — which is why they were still unbuilt.) **A real bug the tests caught, and only a real machine would have:** `step_over` first captured the stack pointer *before* the `JSR`, but `RTS` restores `S` to exactly its pre-`JSR` value — so a predicate waiting for `S` to rise strictly *above* that never fires, and the test exhausted its instruction budget instead of landing after the call. Fixed by sampling the entry SP from *inside* the subroutine, which is also the conceptually right framing: stepping over a call **is** entering it and stepping out. Frame tracking is stack-pointer based rather than JSR/RTS counting, because a program manipulating the stack directly — or an interrupt mid-subroutine — would desynchronise a counter. **Breakpoints outrank the step request:** the shared loop checks them *before* the done-predicate, so a breakpoint inside a subroutine being stepped over fires rather than being silently skipped (tested directly — it is the behaviour a user would otherwise quietly lose). **"One-branch cost" MEASURED across three release runs** of 300,000 instructions: unarmed **103.6 / 108.6 / 104.6** ns per instruction, armed (with the most expensive condition kind, a never-matching memory compare) **100.5 / 107.9 / 104.4** — overhead −3.0%, −0.7%, −0.2%, i.e. the armed table measured *slightly faster every time*, meaning the check sits comfortably below measurement noise next to ~100 ns/instruction of emulation. Three runs rather than one, because a single −3% would be a flattering artefact; the honest claim is "below noise", not "free". The assertion is deliberately loose for the same reason W3-03a's is. **Mode invariant:** both suites green, plus a dedicated test asserting instruction stepping reaches a **byte-identical state hash** to frame stepping over the same span — a debugger that perturbs the machine is showing something the emulator never runs. Gate: fmt 0 · clippy 0 · test 0 (**1040 passed / 0 failed / 11 ignored**) · arch 0 · plan 0.
2026-08-18 W3-07b done — **The PPU catch-up scheduler is built, diverges nowhere, and is honest about buying much less than §1 predicts.** DESIGN, committed before writing code and on the strength of a measurement: skip provably-inert dot runs **inside** the PPU, position-accurate, rather than deferring dots and flushing on observation. The ticket's own note rules out accumulate-and-flush (`CountingBus` polls `nmi_line` after every bus op, so it would flush every cycle); skip-ahead leaves all three dot-granularity observers untouched **by construction**, which is what makes §5's "no divergence" contract reachable at all. **THE MEASUREMENT CAME FIRST AND IT CHANGED THE DESIGN.** Inert-dot fraction, instrumented on real workloads before any scheduler existed: `mmc3_test_2` 26-31%, `cpu_timing_test6` 13%, synthetic rendering-OFF 31.2%, synthetic rendering-**ON 8.0%**. Most of the blargg suite runs with rendering off, so measuring only the suite would have overstated what this buys a real game by four times — that spread is reported everywhere the number appears. **WHAT IT ACTUALLY BUYS, on `machine_frame`: rendering off 732 -> 693 us/frame (5.4% faster); rendering on 1.124 -> 1.116 ms (parity, inside noise).** §1's "~10-20% slower" for lock-step is not what this engine shows, because its idle dots were already nearly free. The accuracy path was measured before and after (interleaved, 3 pairs, ~3% run-to-run noise on this machine) and is **unchanged**; a first cut that put the mode check inside `tick_master`'s per-cycle loop measured a 3.9% accuracy tax and was rewritten to hoist it, so the accuracy arm is byte-for-byte the loop that preceded the ticket — acceptance says in as many words that the scheduler "may not be paid for out of the accuracy mode". **TWO REAL BUGS, BOTH CAUGHT BY THIS PROJECT'S OWN INSTRUMENTS RATHER THAN BY REVIEW.** (1) `mode_diff`'s first run reported UNDECLARED DIVERGENCE on three `mmc3_test_2` ROMs: skipping dots skips no PPU-side A12 edges, but a **CPU-side** edge (a `$2006`/`$2007` access, exactly how those ROMs clock MMC3 with rendering off) sits in `pending_a12_edges` until a dot drains it — the drain is now split out and called once per skipped run. (2) A naive `(240 - scanline) * 341` in the prediction **overflows u16** (81840); in release it wrapped silently and hung `mode_diff`. The prediction is now capped at one scanline, a lower bound that cannot overflow and still cuts the predicate from 89342 evaluations a frame to 262. **NON-VACUITY, INCLUDING WHERE IT FAILED.** Four mutations of the predicate: swallowing the vblank-set dot (241,1) fails 3 tests, swallowing the pre-render clear (261,1) fails 2, calling a rendering visible-line dot inert fails the predicate test only. The last is reported rather than papered over: that dot is behaviourally empty so the equivalence test cannot see it, and a dot mid-scanline is never even asked about because the prediction covers the whole line. **The equivalence test's workload was rewritten because of this exercise** — the first version polled `$2002` without branching on it, and the vblank mutation left every byte of state identical. A workload that never acts on what the PPU says cannot detect a PPU scheduling bug. Evidence: `mode_diff` 52 ROMs compared, **1 divergence, still exactly the declared open-bus one**; `ppu_vbl_nmi` **10/10 under both configs with byte-identical result text and identical frame counts** (including 05-08, the suite W1-05c's "2 dots too wide" landmine sits under, and 09/10, the odd-frame timing the `render_enable_pipe` cap protects); `mmc3_test_2` 6/6. `mmc3_irq_tests` is named in the acceptance but **has never executed in this repo** (protocol mismatch documented at `ppu/tests/blargg_roms.rs`) — said plainly rather than reported as green; `mmc3_test_2` covers the same ground and does run. Because CI has no ROMs (NFR-006), the equivalence property is also checked hermetically over every save-state region, and the predicate's structural rules exhaustively over all 262x341 positions. Gate: fmt 0 · clippy 0 · test 0 (**1054 passed / 0 failed**) · arch 0 · plan 0 · traceability 0 · mode-diff 0. Three new benches were added under `crates/rf-nes/benches/` (in scope); they are deliberately **not** added to `benches/baseline.json`, which is outside this ticket's write scope — `bench-compare.mjs` iterates the baseline, so unlisted benches are ignored rather than breaking the gate, and wiring them in is a one-line follow-up for whoever owns that file next.
2026-08-18 W4-09 done (acceptance corrected) — **The UI smoke flow is real, headless, and caught by mutation; the crate the ticket names could not have built it.** THE PREMISE WAS WRONG AND IS REPORTED, NOT WORKED AROUND: acceptance says "via egui 0.35 inspection protocol", and `docs/TECH_STACK.md`'s UI row says 0.35's "inspection protocol enables agent-driven UI tests". Checked against the crates rather than assumed, that conflates two things and **neither is a CI mechanism**: `egui::Context::inspection_ui` is a debug-info **panel** you draw into a `Ui`, and `egui_inspection` + `egui_mcp` is an MCP **server** driving a live app over a socket — an interactive agent tool. The headless harness is **`egui_kittest`**, which publishes 0.35.0 from emilk/egui itself, same repo and release train, so it satisfies TECH_STACK rule 2's lockstep requirement instead of dragging a second egui version in. Built against that; **recorded as a ruling for Brad to veto**, with the correction carried in the new TECH_STACK row (amending the wrong row is outside this write scope). Licence surface checked FIRST, because it was the cheapest thing that could kill the approach: `Cargo.lock` gains exactly two crates (`egui_kittest`, `kittest` — AccessKit was already in the tree) and `cargo deny check licenses` passes clean; the `wgpu` and `snapshot` features are deliberately off. **`eframe::CreationContext::_new_kittest` exists in eframe 0.35**, so the harness drives the REAL `RetroForgeApp` — no test-only shim, and the app-shell refactor this looked like it would need turned out to be unnecessary. **THE FLOW:** boot → assert the controls bar exists → assert the honesty badge reads `NES · Accuracy` (law 6, before any ROM) → open a synthetic in-test NROM (built, not fetched: `roms/` is gitignored and CI never has it, NFR-006) → click Run → poll to first frame → assert the transport now reads Pause and the badge STILL reads Accuracy → open and close all five panels (Layers, Controls, Library, Settings, Debug Viewers), each asserted closed before, open after, and closed again after → assert the core is still running and the video output survived. **TWO VACUITY TRAPS HIT WHILE WRITING IT, both recorded in the test's own module doc.** (1) At the harness's default window size **every panel window rendered zero accessible nodes** — the assertions would have been written against an empty tree and passed forever; the 1600x1000 harness size is load-bearing, not cosmetic. (2) The emulator frame is an `egui::Image` and contributes **no** labelled node, so no accessibility query can distinguish a running emulator from a permanently black window — hence `RetroForgeApp::has_presented_frame`, asserted directly. **NON-VACUITY PROVEN BY MUTATION against the real app:** the Library window silently not opening, the mode badge losing its mode text, and a checkbox wired to the wrong field each fail the test, at the assertion that should catch them. **NFR-004, split honestly.** "ROM load to first frame ≤500 ms" IS measured end to end through the shipped path — file read, identity hash, per-game settings, core-thread spawn, first completed frame, bundle hand-back, texture upload — and asserted: **46 ms against the 500 ms budget**. "Cold start to interactive ≤2 s" is **reported as a floor and deliberately NOT asserted** (39 ms): the harness constructs an `egui::Context` directly, so it excludes window creation, winit startup, wgpu device init, font atlas upload and the library disk scan — most of what a real cold start spends its time on. Asserting it would have manufactured a passing NFR-004 out of a measurement that omits the expensive half. A real cold-start number needs a windowed run, which is exactly what CI cannot do; that gap is stated rather than papered over. `RetroForgeApp::open_rom_path` is now `pub` because the native file dialog is the one step no headless harness can drive — the test calls what the dialog's callback calls, so everything after the picker is the shipped path. CI gets its own named step with `--nocapture`, same pattern as the golden-frame step, so the NFR-004 numbers land in the log. Gate: fmt 0 · clippy 0 · test 0 (**1055 passed / 0 failed**) · arch 0 · plan 0 · traceability 0 · licences 0.
2026-08-18 W4-10a done (split from W4-10) — **Per-chip trace rings, the trace viewer, lz4 trace-to-file, and a pay-for-use gate that can fail.** SPLIT FIRST, ON BRAD'S RULING: W4-10 bundled three self-contained criteria with a fourth that **could not be built inside its write scope at all** — `NesBus` exposes no APU accessor, so `Apu::channel_outputs` is unreachable from `retroforge`, and `crates/rf-nes/**` was not in scope. W4-10b carries that, with the finding that an accessor alone would not have sufficed either: `channel_outputs()` is an instantaneous getter and a scope needs a waveform, so sampling it per scanline would give ~262 points against ~800 audio samples per frame — 3x decimated, aliasing the high channels. **DEBUGGER.md §2 ASKS FOR SOMETHING rtrb CANNOT DO, and the resolution is written into the seam rather than fudged.** §2 wants both "never blocks the core thread" and "overflow drops oldest"; verified against the vendored rtrb 0.3 source, `Producer` has only `push`/`is_full`/`slots` and `pop` belongs to `Consumer`, so the core thread physically cannot evict the oldest entry. Two rings, each honouring the half it can: the **transport** drops the newest and counts it, the **scrollback** drops the oldest as it drains — which is the ring the user actually scrolls. `TraceStats` keeps the two losses apart on purpose, because transport loss means the trace has **holes** and scrollback loss means it merely **scrolled**, and only the first raises DEBUGGER.md's truncation flag. **THE TRUNCATION TRAP IS RUN, NOT ASSERTED:** a flag no test sets is indistinguishable from one that is broken, so the test overruns a 65 536-slot transport by 5 000 entries and checks the flag AND that delivered-plus-dropped equals pushed AND that the survivors are the *oldest* — a transport that silently dropped everything would pass a flag-only check. **The file writer is verified by decompressing what it wrote**, not by checking the file is non-empty: `lz4_flex`'s `FrameEncoder` buffers, so a frame that is merely dropped is a truncated file a decoder rejects, after the UI has said "trace saved". lz4_flex over lz4 (pure Rust, MIT, no-unsafe-by-default vs C bindings in a workspace that lints `unsafe_code`); frame API verified against vendored 0.14.0 source; `cargo deny` clean. **The CPU trace shares ONE formatter with the golden-trace gate** (`rf_nes::trace::format_trace_line`), which DEBUGGER.md §2 requires in as many words — a second formatter would be a second thing to keep correct with only one of the two under test. The non-CPU chips are fed from the `CoreEvent` FIFO W4-00 already emits rather than new hooks in rf-nes (out of scope), and that trade is stated in the code rather than hidden. **AC4's bench has two arms that genuinely differ, and a third that makes the comparison falsifiable.** The run loop dispatches to two whole loops rather than branching per instruction, so "compiled-out" is not a stand-in — it is the function a debugger-less build would call. The **noise threshold (5%) was written down before measuring**, sized on the ~3% run-to-run figure W3-07b measured on this machine, so the result cannot be within noise by construction. Measured: **compiled-out 1.135 ms/frame, idle 1.126 ms/frame (0.992x, budget 1.05x), armed 2.875 ms/frame (2.53x, 274 897 entries captured over 60 frames)**. The armed arm exists because without it "idle is free" would pass just as happily against a trace that captured nothing; both anti-vacuity assertions (entries captured, armed actually costs more) are part of the gate. Wired into CI as its own named step, release + `--ignored`, alongside the determinism double-run. Gate: fmt 0 · clippy 0 · test 0 (**1065 passed / 0 failed**) · arch 0 · plan 0 · licences 0.
2026-08-18 W5-01 done — **RF-Scroller's real profile: normalized identity, a RAM map derived twice, and a near-miss worth recording.** All three criteria met: `[[identity]]` carries the NORMALIZED (header-stripped) hashes of the CI-built fixture (`sha256 f009d214...0bc239`), `retroforge-tool profile validate` passes, and `retroforge-tool profile hash <fixture> <profile>` reports **MATCH**. Note `fixtures/nes/rf-scroller/rom.sha256` pins the RAW hash (`c79f6f61...`) because that is what a build script can check — the profile deliberately does not, per FR-CORE-011 and `rf_cart::hash`'s rule that the raw hash is diagnostics-only, never identity. **THE NEAR-MISS:** a stale local `.dbg` left from an older build put `columns_streamed` at `0x602D` and `frame_counter` at `0x602E`; the real W2-10a build has `camera_y` at `0x602E` and `frame_counter` at `0x6030`. FORMAT.md's own "Address re-pin (W2-10a)" section warns about exactly that ("any test or tool that hardcodes `0x602E` for `frame_counter`..."). A profile built from the stale file would have read the wrong byte for two entries and looked entirely plausible. **The fix was to make the symbol dump admissible rather than to trust it:** re-linked with `-g --dbgfile` and verified the ROM is BYTE-IDENTICAL to `rom.sha256`, so the symbols provably describe the pinned build; then cross-checked every address against FORMAT.md's own table, which agrees. Both sources cited per FR-PROF-003. **Two more errors caught before close, both of which would have validated while being wrong:** `level_rle_data` was written as 256 bytes (round, guessed) when `leveldata.h` names `LEVEL_RLE_BYTES = 246` — a length past the array end hands a decoder trailing bytes that are not level data; and `metatile_table`/`level_column_offset` were typed `ptr_table` (copied from the W4-02 synthetic demo) when both hold plain one-byte values, which would tell a decoder to dereference tile ids. **`[entities]` points at the OAM shadow ($0208, stride 4, 12 gems) and that is the honest answer, not a shortcut:** this ROM has no entity struct array — every gem's world X is a compile-time constant and they share one Y, so the only per-entity RAM state is `gem_order[]` (which logical gem occupies which OAM slot). Pointing the section at a RAM address that does not hold entity data would validate and read garbage. **No `active` field, deliberately:** the schema supports one and it would have been easy to write, but `update_gems()` writes all twelve gems unconditionally every tail frame and nothing parks one off-screen — the only sense in which a gem is inactive is that the PPU's 8-per-scanline evaluator dropped it, which no RAM byte records. A masked predicate would have validated and been read as authoritative while meaning nothing. **One gap, reported rather than papered over and filed as a ticket obligation:** nothing asserts the `[[identity]]` block still matches the fixture CI builds. W5-01's write_scope was `profiles/nes/rf-scroller/**` only, so the test could not live here; it is now recorded in **W5-02b's notes**, which already needs the built fixture present. Gate: fmt 0 · clippy 0 · test 0 (**1065 passed / 0 failed**) · arch 0 · plan 0 · traceability 0 · profile validate 0 · profile hash MATCH.
2026-08-18 W5-02a done (Nova blocked, reported) — **The `metatile_screens` decoder family: a pure function of ROM bytes, driven entirely by profile data, and mutation-proven against the real fixture.** Both acceptance criteria met. `rf_enhance::decode::metatile_screens` takes a byte slice and a `Spec` and returns a grid — no `EmuStepper`, no `NesBus`, no `CoreSink`, no frame anywhere in the module or its tests, which is what lets a level view be built once at load rather than re-derived per frame. `spec_from_profile` resolves everything from the shipped `profiles/nes/rf-scroller/profile.toml`, so a profile whose tables move breaks the suite rather than quietly decoding somewhere else. ARCHITECTURE §3 already has the `ENH --> PRO` edge, so the new `rf-profiles` dependency is not a new boundary. **THE DECODER ENFORCES THE INVARIANT THE ROM'S OWN READER TRUSTS, deliberately.** FORMAT.md is explicit that `decode_column()` in the fixture "has no bounds/sum check and would silently mis-decode a malformed table. A shipped `metatile_screens` decoder should decide for itself whether to add that defense." This one refuses rather than truncating or padding, and the reasoning is the difference between the two readers: the ROM's runs against data its own build produced, while this runs against whatever a **profile author** pointed it at — and the overwhelmingly likely cause of a column that does not sum to `height` is a wrong table address in a profile someone is still writing. Padding it would hand them a level view subtly wrong everywhere that looks fine, which is the worst possible outcome for a tool whose job is showing the truth about a ROM. **VACUITY REFUSED AT EVERY LEVEL.** A decoder test asserting "48x14 `u8`s came back" passes against a function returning zeros, so: the spec is checked against `leveldata.h`'s own constants; the format's invariant is **re-derived from the raw RLE bytes independently of the decoder** and compared column for column; FORMAT.md's described content (solid ground row at the bottom, alternating landmarks one row above) is asserted as structure; and a distinct-id count rejects a fill. **Three decoder mutations all caught:** an off-by-one in the column-span arithmetic (4 tests fail — this is the single most likely bug in a packed-RLE reader and the one a shape check cannot see), row-major vs column-major indexing (1), and silently padding a short column instead of refusing (1). **A fourth trap is pinned that would not have crashed:** feeding the RAW iNES file instead of the normalized image shifts every table by 16 bytes and produces a plausible wrong level — the test asserts the two never agree. **The suite cannot pass having asserted nothing:** absent the fixture it skips locally but **fails on CI** (`gpu_or_skip`'s rule from W3-06), verified by moving the build directory away and watching it fail. **NOVA THE SQUIRREL IS NOT DELIVERED, and that is a blocker rather than a choice.** `profiles/nes/nova-the-squirrel/**` is in the write_scope but appears in NEITHER acceptance criterion. It has no `tests/rom-manifest.toml` entry and no build recipe here, so there is no ROM to hash and `[[identity]]` would have carried invented numbers — the exact false provenance W4-02 refused. Unblocking it needs a `[[git_artifact]]` pinned checkout plus a build step (it is GPLv3 source), touching the manifest and `scripts/**`, both outside this scope; recorded in W5-02a's notes with the reason it matters: GAME_PROFILES §2 adds families when **>= 2 games** need the shape, and `metatile_screens` has exactly one subject, so its generality is asserted by the spec rather than demonstrated — the decoder's own module doc says so, and the `rom_map` label contract has never been tested against a codebase that did not invent it. Family recorded as **version 1** (schema v0 has no `decode.family_version`; §2's versioning clause is honoured by writing it down, not by adding the field). Gate: fmt 0 · clippy 0 · test 0 (**1071 passed / 0 failed**) · arch 0 · plan 0 · traceability 0.
2026-08-18 W5-02b done (amended, tail waived) — **The offline decoder is validated against the running game, and the 15 columns it is not validated on are diagnosed rather than hidden.** THE TICKET WAS AMENDED FIRST, on Brad's ruling, because two of its terms were unsatisfiable as written. (1) "at least 3 RF-Scroller levels": the fixture has exactly ONE level and ONE area — FORMAT.md says so in as many words ("exactly one area, so this is the degenerate (area-count = 1) case"). Three slices of one 48-column grid decoded by the same code path prove nothing three times; the real second and third subjects were to be Nova the Squirrel, blocked upstream by W5-02a. (2) "golden screenshots" became an EXACT decode-vs-VRAM comparison, which is a strengthening: two renderings can agree while both misread the ROM, whereas the nametable bytes the game itself streams are the ground truth for "in-game appearance". Scope amended (vetoable, recorded): `crates/rf-harness/**`, and that was not optional — validate-arch rule 3 exempts only retroforge/rf-harness/rf-nes/rf-snes from the no-direct-core law, so rf-enhance can never run a core and the comparison cannot live in the crate the decoder lives in. **PROVEN AND GATED: all 64 columns `init_video()` preloads, byte-exact.** That snapshot is of a quiescent machine — the streamer is camera-driven, so nothing moves until input arrives — which is the one moment VRAM can be read without tearing or recycled slots. Plus a mutation gate (flipping one metatile tile id in the ROM handed to the decoder makes the comparison fail; it targets the metatile table rather than level data because that is the subtler failure — every column still decodes and sums correctly, only the tiles are wrong) and **the `[[identity]]` drift gate owed by W5-01**, which W5-01's own write_scope could not host. **THE 15 UNVERIFIED COLUMNS, DIAGNOSED.** Six (raw 64, 78-82) are byte-identical to the occupant they replace, so the frame their write lands is unobservable by any VRAM-sampling method. Nine (metatile 43-47) are torn in the fixture's own final VRAM and stay so 30 frames after streaming ends. **What was ruled out, by measurement:** settling (BLIT_SETTLE at 3, 8 and 20 frames gives exactly 15 every time); the decoder (W5-02a verified it against an independent hand walk of the raw RLE bytes for all 48 columns); and single-snapshot artefacts (a final snapshot is strictly WORSE at 47 of 96, which is what revealed the window genuinely moves — VRAM holds 64 raw columns and the level has 96, so slots recycle while the player walks). **The wrong tiles are ISOLATED, not a truncated tail** — raw 88 has rows 18, 19, 24 wrong with correct tiles on both sides — which rules out dropped writes (one lost write shifts every later row under the +32 auto-increment, corrupting ~20 rows) and partial writes (contiguous tail). Isolated tiles with correct neighbours mean writes landing at the WRONG ADDRESS. **Filed as W5-02c** with the leading hypothesis and its precedent: FORMAT.md records W2-10a already finding and fixing this exact class of bug once, where tail-frame update cost pushed OAM DMA into the PPU's dots 257-320 window — a genuine hardware-accurate corruption mode, not an rf-nes bug. If that is what this is, the emulator has found a bug in our test ROM and the fix belongs in the fixture; W5-04 now depends on W5-02c so the MVP acceptance pass cannot run over a visibly wrong level. **The whole-level test ships `#[ignore]`d, NOT weakened to "at least 81 columns"** — a threshold set to whatever currently passes is fitting the target to the arrow, and it coming off `#[ignore]` is W5-02c's acceptance. Gate: fmt 0 · clippy 0 · test 0 (**1074 passed / 0 failed / 1 ignored**) · arch 0 · plan 0 · traceability 0.
2026-08-18 W5-03 done — **The game-aware view exists: a full-map camera over a profile-decoded level, with live sprites at world positions.** All four criteria met, as DATA rather than pixels: `rf_enhance::level_view` builds a `FullMap` or `Ultrawide` `SceneGraph` over a `DecodedLevel`, carrying a `SpriteSet` of live entities and the original-viewport outline as an `OverlayCmds` rect. GPU compositing of a `SceneGraph` is W4-03c's job and this write_scope cannot reach the renderer — the same seam W4-03b recorded for the ultrawide camera. **THE BUG THE WHOLE MODULE IS SHAPED AROUND: screen space vs world space.** OAM holds SCREEN coordinates; a full-map view draws the LEVEL; so every sprite must be lifted by the profile's `[camera].x`. Getting that wrong does not crash and does not look broken — the sprites simply stick to the viewport while the level scrolls beneath them, which reads as "the overlay is a bit off" rather than as a coordinate bug. So `sprites_in_world` takes the camera as a **required** argument and never defaults it, and every test asserts positions **against a moved camera** rather than asserting layer counts or sprite counts, which would pass against an entirely screen-space implementation. The end-to-end test drives the real fixture, walks the player 900 frames, and pins that the composited world positions track the live camera — plus that the fixture actually scrolled, without which the comparison is between two identical states. **Two honest details.** `[camera].x` is read as a full little-endian u16, tested specifically, because a low-byte-only read works for the first 256 pixels of a level and then silently wraps — the kind of bug that survives a demo. And `active` handling respects the profile: an explicit mask when there is one, the platform's own off-screen park (Y >= 0xEF) when there is not, which is RF-Scroller's case because that ROM has no activity flag and W5-01 deliberately declined to invent one. A ROM with no matching profile degrades to no session, never an error — enhancements are opt-in overlays over an unmodified simulation (law 6). Criterion 4 verified by running the existing suites unchanged: `mode_invariant_corpus` 6/6 and `sprite_overlay_mode_invariant` 3/3. `rf-profiles` promoted from a dev-dependency of `retroforge` to a real one: the shell is the only layer that knows a ROM's identity hash AND can reach the filesystem. Gate: fmt 0 · clippy 0 · test 0 (**1083 passed / 0 failed**) · arch 0 · plan 0.
2026-08-19 W4-11 done — **Save-state manager modal: 10 slots + auto-slots, asserted through W4-09's harness rather than a checklist.** All three criteria. **Mode-at-save and the 'contains mods' flag are DERIVED from the container's own chunk list** (`ENHC` -> Enhanced, `PROF` -> contains mods), not stored alongside it — a sidecar field would be a second source of truth that can disagree with the state, and it would disagree in the worst direction: a state labelled Accuracy that restores enhancement data carries a session out of the reference mode, which law 6 exists to prevent. Reading the chunk list cannot disagree with the chunk list. **The pre-flight note's question is answered: no new readback was built.** The shell already holds the only RGB that exists (cores emit indexed pixels; the palette is applied host-side, ARCHITECTURE §3) and `rf_renderer::png` already encodes — both from W3-04. The thumbnail is a box-filter downscale written as a **sidecar PNG**, never a new chunk: a screenshot is not machine state and SAVE_STATES.md's chunk list has no slot for one. Averaging rather than sampling is tested with a frame that is black except one 2x2 block, which a nearest-neighbour downscale would drop entirely. **Migration warnings are surfaced, not re-invented:** `load` takes a `MigrationRegistry` so the caller decides what this build can migrate, and §3.2's last clause becomes displaying the `LoadWarning::Migrated` entries `rf-state` already produces — listed FIRST and worded as a change to the user's data, because a state that loaded after migration is not the state that was written. The listing path deliberately uses `decode_default` (no migrations), so browsing a directory can never silently convert anything on disk. A corrupt slot reads as empty rather than taking the other twelve down with it. **ACCESSIBILITY FINDING worth carrying forward:** measured against the real tree, NEITHER a bare `ui.label` NOR a hover-sensed `egui::Label` contributes an accessibility node — both are invisible to a screen reader and to W4-09's harness. Every information-bearing label in this modal is a `selectable_label` as a result. That is the same trap W4-09 recorded for the emulator viewport, and it now has a second instance and a stated rule. The save command carries a slot *stem* across the thread boundary, so `SlotId::from_stem` is round-tripped and asserted to reject `slot0`, `slot11` and `../../etc/passwd`. Gate: fmt 0 · clippy 0 · test 0 (**1090 passed / 0 failed**) · arch 0 · plan 0.
2026-08-19 W5-06 done (scope amended) — **The profile authoring loop, and a walkthrough that is executed rather than described.** All four criteria. Scope amended on Brad's ruling to add `docs/**`: criterion 4 is a walkthrough DOC and the original scope had nowhere to put one. **`docs/AUTHORING.md` is generated against a test that runs it** (`authoring_walkthrough.rs`: annotate -> export -> decode -> validate -> golden, against the real fixture), so the doc cannot drift from the tool without a test failing. **R-A2: time to first decoded level is 0.40 ms of machine time** — and the doc says plainly what that excludes (finding the addresses in the debugger; writing the `[decode]` section, which no tool here infers from a list of addresses), because quoting a machine number as though it covered the whole loop would overstate the tool by orders of magnitude. What it does say is that **the loop is not the bottleneck**: at sub-millisecond re-decode an author sees the result before their hand leaves the keyboard. **HOT-RELOAD POLLS mtime RATHER THAN USING `notify`, and not merely to dodge a dependency:** the shell already repaints continuously so one `stat` per repaint is below the noise floor of a frame that uploads a 240 KB texture; a watcher's callback arrives on its own thread at the OS's convenience, so testing one means sleeping (flaky) or mocking the watcher (testing the mock), whereas `Watch` is a pure function of two `fs::metadata` calls and its test asserts BOTH that it fires on save and that it stays quiet otherwise — the half a watcher's tests usually skip. The honest limit is in the module doc: a change made and reverted between two polls is invisible. **Decode errors carry the ROM offset the author typed**, rendered in hex like every other ROM address in this project; a TOML syntax error is asserted to carry NO offset, because an offset the author cannot act on is worse than none. The preview is a metatile-id grid rather than a rendering, on purpose: a wrong palette makes a correct decode look broken and a right one can make garbage look plausible. The preview test asserts the preview's CONTENT changes when the column table moves, not merely that a reload happened. Polling is gated on the panel being open (DEBUGGER.md §6's pay-for-use rule one layer over), and the Author control only appears when a profile actually claims the open ROM. Gate: fmt 0 · clippy 0 · test 0 (**1096 passed / 0 failed**) · arch 0 · plan 0 · traceability 0.
2026-08-19 W4-10b done — **Audio channel scopes with mute/solo, and a proof that muting cannot perturb the emulator.** All three criteria. Per-channel streams are decimated by the **same accumulator** as the mixed output, so a host summing them gets the same timebase — measured at >10 000 samples over 20 frames, i.e. audio rate, not the ~262 points per frame a per-scanline sample of `channel_outputs()` would have given (which is the reason W4-10 was split in the first place). **MUTE IS A HOST-SIDE MIX AND IT IS PROVEN, NOT ASSERTED:** `EmuStepper::state_hash` — SHA-256 over every save-state region — is byte-identical across **all 32 mute combinations** and all 5 solo cases, with capture on and the host mix actually performed before the hash is taken. That matters because `determinism.rs` and the `.rfreplay` format hash the same value: a mute that reached the mixer would make two sessions that muted different channels produce different replay hashes for identical play. The consequence is written into `rf_debugger::audio_scope`'s module doc so nobody "fixes" it: muting changes what you HEAR but not what the emulator DOES. **ANTI-VACUITY:** those invariance tests pass trivially against a capture that produces nothing, so a fourth test pins that capture is real, at the mixed rate, shares one timebase across channels, and that pulse 1 and triangle produce genuinely DIFFERENT streams — without which a mute could not be audible and the mix tests would prove nothing. **Two design decisions worth keeping.** Solo is evaluated at mix time, never stored as "mute everything else": storing it eagerly loses which channels the user had muted *before* they soloed, so un-soloing would silently un-mute them. And scope traces keep **min AND max** per bucket rather than an average — an averaged square wave is a flat line at its DC offset, the single most misleading thing an audio scope can show. Channel samples are scaled by the channel's own 0-15 range rather than through the mixer's non-linear curve, so a channel's trace does not move when a *different* channel gets louder. Pay-for-use throughout (DEBUGGER.md §6): capture is off by default, buffers are freed when it is turned off, and traces are reduced to 64 points on the core thread so a frame's 5x735 samples never cross the channel. `rf-debugger` still has no `rf-nes` dependency — the shell mediates, as it does for every other viewer. Gate: fmt 0 · clippy 0 · test 0 (**1106 passed / 0 failed**) · arch 0 · plan 0.
2026-08-19 W5-02c attempt 1 — **hypothesis tested, refuted, reverted.** Theory: on tail frames the gem/blink/vertical-area work overruns vblank, the top-of-loop `while ((PPU_STATUS & 0x80u) == 0)` exits immediately because the flag was ALREADY set, and `stream_chunk`'s `$2007` writes then land during rendering where they corrupt the address (real hardware behaviour, nesdev PPU_registers). It fit the evidence well: corruption arrives in whole `STREAM_CHUNK_ROWS`(2)-sized units, only in tail columns, and main_loop was completing 0.98 iterations per PPU frame there. **The fix was implemented and measured rather than reasoned about: 15 disagreeing columns became 17, not 0.** Everything is reverted — fixture source, `rom.sha256`, and the profile's re-pinned identity and offsets — verified by a deterministic rebuild and a `profile hash` MATCH. **What the attempt bought, and it is not nothing:** the 0.98 figure is NOT evidence of missed vblanks (it survived the fix); corruption is per-CHUNK, so it is a property of specific FRAMES rather than of rows or RLE data; and it is not the top-of-loop wait, since forcing every streaming frame to start at a caught vblank edge changed WHICH columns broke but not how many — pointing at something whose cost varies frame to frame inside the streaming path rather than at its entry. Three next steps are written into the ticket, the first being to instrument for real (W4-10a's trace rings already capture PPU writes with frame position) instead of inferring, and the third being to run the same ROM in Mesen to rule the emulator in or out. The ticket also now records, from having done it once, that any ROM change moves every `[[rom_map]]` offset (the tables shifted by 0x3F) as well as the identity — so a re-pin is part of the fix, not a surprise. W5-02b's identity-drift gate caught that within seconds, which is what it was built for. Gate unchanged and green: **1106 passing**, fmt 0 · arch 0 · plan 0 · profile hash MATCH.
2026-08-19 W5-02c done (attempt 2) — **The emulator was right and the fixture was racy: root-caused by instrumentation, fixed, 96/96.** ROOT CAUSE: `stream_chunk()` ran AFTER `read_buttons()` (eight `$4016` reads under cc65's codegen) and the 16-bit camera arithmetic, so it started around scanline 256 of a vblank that ends at 260 and its last `$2007` writes landed on **scanlines 0-1 — during rendering**, where the PPU owns `v` and a write goes to whatever address rendering left there (nesdev PPU_registers). rf-nes was faithfully reproducing a real hardware corruption mode, exactly as the ticket warned it might. **HOW IT WAS FOUND, and the contrast with attempt 1 is the lesson:** attempt 1 reasoned from a plausible story (a late-starting vblank poll) and made things worse, 15 disagreeing columns to 17. Attempt 2 stepped the machine instruction by instruction and recorded the PPU scanline at every playfield VRAM write — derived from `master_cycle`/`frame_count`, both already public, so no `rf-nes` change and no scope amendment was needed. The writes clustered at `{0, 1, 256, 257, 258}`: 256-258 correct late-vblank streaming, 0-1 the overrun, hitting exactly tile rows 16 and 24 — the rows W5-02b had measured as wrong. **THE FIX IS ORDERING, NOT SPEED:** `stream_chunk()` now runs first after the vblank wait, on the previous frame's demand target, which costs one frame of lookahead and nothing else because the streamer already runs `STREAM_MARGIN_TILES` ahead. Same shape as W2-10a's fix for the OAM DMA. The carry variable is declared after every other static **on purpose** — cc65 assigns BSS in declaration order, so declaring it earlier would have shifted `gem_order[]` and silently staled FORMAT.md's documented addresses and the shipped profile; the symbol dump confirms it landed at `$606F`, above `gem_order` at `$6063`, with every documented address unchanged. **`the_offline_decode_equals_what_the_rom_streams_across_the_whole_level` is 96/96 and came OFF `#[ignore]` rather than being weakened** — which is why W5-02b refused to lower it to "at least 81". ROM re-pinned (tables moved by `0x0A`) and the profile's identity and `rom_map` with it, verified by deterministic rebuild and `profile hash` MATCH. **W2-10a's frozen split-timing histogram was re-baselined, with the safety check recorded rather than assumed:** the invariant it protects is `later_than_18` (nothing crossing into vblank) and it is UNCHANGED at 734 for the top-of-frame pair; what moved is a redistribution inside the safe early window. Re-baselining with a recorded reason is the established precedent — W2-10a and W2-21 both did it. W5-06's authoring tests now derive table offsets from the profile instead of hardcoding them, so the next rebuild will not break them. Gate: fmt 0 · clippy 0 · test 0 (**1106 passed / 0 failed**) · arch 0 · plan 0 · traceability 0 · profile hash MATCH.
2026-08-19 W5-04 evidence pass — **8 of 11 MVP checkboxes now checked WITH evidence; the MVP is NOT green, and the remaining three say why.** Each checked line in `docs/MVP.md` now carries the command that proves it and the ticket that built it, so the box is re-verifiable rather than a claim. **NOT BUILT: the Lua player-position overlay.** W4-04 shipped the sandboxed host, the capability model and the write ledger, and `draw_overlay` exists as a manifest capability FLAG — but nothing exposes a profile's `memory_map` addresses to a script and nothing draws. Every ingredient is present (W5-01's published addresses, W5-03's `OverlayCmds` layer, W4-04's host) and none of them are connected. That is the last MVP feature gap and it needs its own ticket. **PARTIAL: the Accuracy-vs-Enhanced hash run** is proven and gated but over 10-frame corpora, not the 5000-frame RF-Scroller run the line specifies — same property, different duration. **PARTIAL: the un-profiled-scroller demo** — every mechanism exists and is unit-gated (rf-enhance 68 passed, W4-03a/b/d, with W4-03d driving scene identity against the real ROM), but the section requires the demos be "recorded + reproducible via replay files in-repo" and no `.rfreplay` for an un-profiled scroller is checked in. **AND THE TICKET'S OWN SECOND CRITERION, "demo capture recorded", still needs a human** — a video is not something the suite can produce. W5-04 is therefore back to `todo` rather than closed: its acceptance is "every checkbox checked with evidence links", and three are not. What IS solid is now written down: SingleStepTests 100%, nestest byte-exact, blargg incl. ppu_vbl_nmi 10/10 and sprite_hit 11/11, 10k-frame determinism and replay identity, save-state round-trip, the layer boundary, RF-Scroller's full-level decode verified on **all 96 raw tile columns** against the running game, sprite-limit bypass, and the product floor including **60.15 fps measured** with FrameBundle assembly on. Gate: fmt 0 · test 0 (**1106 passed / 0 failed**) · arch 0 · plan 0.
2026-08-19 W5-07 done — **The last MVP feature gap is closed: a Lua script now reads live memory through profile-published addresses and draws an overlay that follows the player.** W4-04 had built the capability GATE and left the data path stubbed — `rf.mem.read_u8` returned a literal 0 and `rf.gui.*` were no-ops — with a comment saying wiring a live machine through was the shell's to give. This is that wiring; the gate is untouched and still means a denied capability makes the function ABSENT rather than present-and-refusing. **SCOPE WIDENED AT FILING to include `plugins/**`, and that was the difference between meeting the letter and the point:** the shipped example hardcoded `PLAYER_X = 0x0300` — the wrong address (RF-Scroller's is `$6029`), read as `u8` when the profile declares `u16`, and not profile-published at all. MVP.md says "using profile-published addresses" in as many words. The example now contains **no address literal**; it asks `rf.profile.addr("player_x")`. **THE LIFECYCLE FINDING, caught by the tests rather than by review:** a script resolves `rf.profile.addr` once **at load**, because that is the natural way to use a published map and is what the example does. A host that publishes labels only after `load` gets nil forever — the script runs, faults nothing, draws nothing, and looks like a broken overlay rather than a lifecycle mistake. Hence `ScriptHost::load_with_bridge`. **`rf.gui` draws in WORLD space**, stated in the API doc rather than inferred: a world-space profile value goes straight through, and a script wanting screen space subtracts `camera_x` itself. Silently adding a camera would reproduce exactly the bug W5-03's module doc warns about. Two smaller calls, both about not breaking what exists: `rect`'s colour is optional because W4-04's stub accepted any argument list and scripts already call `rect(x,y,w,h)`; and `rf.gui.text` stays a no-op that SAYS SO in the log rather than pretending, because the `OverlayCmds` layer carries lines and rects only. **VACUITY REFUSED:** the stub returned 0 and 0 is a plausible memory value, so the tests assert reads return what the host published (0xAB; 0xCDAB little-endian), that an out-of-window read is 0 rather than a fault, that an unknown label is nil, and — the headline — that the marker's position **changes as the player walks** and sits exactly at `player_x`. The end-to-end test runs the **shipped** example script, not a private copy, because a test with its own script could pass while the shipped example stayed broken, which is the state W4-04 left it in. **docs/MVP.md is now 9 of 11 checked**; the two remaining are partials (a 10-frame mode-invariant corpus where the line asks for 5000 frames, and a missing `.rfreplay` for the un-profiled-scroller demo), not missing features. Gate: fmt 0 · clippy 0 · test 0 (**1110 passed / 0 failed**) · arch 0 · plan 0 · traceability 0.
2026-08-19 W5-08 done — **docs/MVP.md is 11 of 11 checked, zero unchecked.** Both remaining partials closed at the scale the lines actually ask for. **THE 5000-FRAME BOUNDARY RUN:** Right held throughout, both modes, every frame's core state hash compared and identical. It carries its own loop rather than joining `CORPUS`, for two reasons stated in the file — `CORPUS` is a `const` of hermetic synthetic ROMs while RF-Scroller is gitignored build output CI produces separately, and `CORPUS`'s runner feeds `InputFrame::empty()` while an idle RF-Scroller never scrolls, never streams and never reaches the tail scenes. **The anti-vacuity assertion is what makes 5000 mean anything:** two runs of a game that never did anything would also agree at every frame, so the test pins >100 **distinct** video frames (observed: **312**) and that the machine did not end in the state it started in. **THE REPLAY:** `fixtures/replays/unprofiled-scroller.rfreplay` (900 frames) is checked in and a test replays it, asserting the stitched canvas grows past one console viewport and that a single continuous scroll stays **one** scene. The recording step is a separate `#[ignore]`d test — one that rewrote a checked-in artefact on every `cargo test` would dirty the working tree every run — and the replaying test verifies the ROM hash first, so a fixture rebuild fails loudly rather than replaying stale inputs into a different game. **"Un-profiled" describes the SESSION, not the ROM, and the test says so** instead of letting a reader assume: the stitcher, fog and scene identity never consult a profile, which is exactly what makes them the generic fallback, so RF-Scroller driven without loading its profile is a faithful un-profiled session. Alter Ego — which the MVP line names first — is fetch-only with no redistribution grant (W0-03), so no replay of it could be checked in and the "in-repo" half of that requirement could not be met with it at all. Both gates are wired into CI as their own named steps, and both FAIL rather than skip when the fixture is absent there. Gate: fmt 0 · clippy 0 · test 0 (**1111 passed / 0 failed**) · arch 0 · plan 0.
2026-08-19 W5-04 done — **THE MVP GATE IS GREEN: docs/MVP.md is 11 of 11, every box carrying the command that proves it.** Each checked line names the command and the ticket, so a box is re-verifiable rather than a claim. Scope amended on Brad's ruling ("automation counts for now") to add `crates/retroforge/**`, so the demo capture is PRODUCED by a harness: it regenerates from the checked-in replay and the deterministically-built ROM, which means anyone can reproduce it and a change that breaks the feature changes the image — whereas a screen recording keeps looking right forever after the thing it shows has broken. **THE CAPTURE CAUGHT ITS OWN BUG, by looking at the output instead of trusting it.** The first version copied tile pixels straight through, but `pattern::tile_to_rgba` writes alpha 0 for palette index 0 ("transparent where nothing drew"), so the whole sky was transparent and a PNG viewer rendered it **white** — a white-sky reconstruction sitting next to a black-sky console panel, in an image whose entire purpose is showing the two agree. It now alpha-tests and composites onto the game's own `area_palette[0]`. Downscaled 3x with the reason recorded rather than left as a magic number: `rf_renderer::png` writes STORED deflate blocks so a full-size sheet is 4 MB; teaching that encoder to deflate is a real follow-up. **`docs/evidence/local-gate.json` REGENERATED** — W4-10b's per-channel audio capture touched `crates/rf-nes/src/apu`, which staled the `apu_test` evidence and turned `validate-evidence.mjs` (a CI step) red. Full local gate re-run: **2 550 000/2 550 000 vector cases, nestest 8991/8991 lines, ppu_vbl_nmi 10/10, sprite_hit_tests 11/11, accuracy table 31/31**. Worth knowing for whoever next touches a core: any change under rf-nes's apu/system paths stales that file, and the fix is `scripts/local-gate.sh`, not a waiver. Gate: fmt 0 · clippy 0 · test 0 (**1111 passed / 0 failed**) · arch 0 · plan 0 · traceability 0 · evidence 0.
2026-08-19 W6-00 done — **SNES phase entry: refined, ticketed, and two findings recorded before anyone starts.** All three criteria. No 13-point tickets remain (an earlier pass had already split W6-01..04 into a/b halves), so the split criterion is satisfied by verification — recorded as such rather than left looking undone. **RF-Scroller-S is filed as W6-05** (D-001 names it by name and FR-CORE-037 gates on it, so it is a doctrine obligation, not a nice-to-have), and **the libSFX LoROM/HiROM mirror-map fixtures as W6-06**, together with the toolchain they need. **W6-06 was split out of W6-05 deliberately:** the toolchain is a prerequisite for every SNES fixture, is independently useful, and is the piece most likely to need a TECH_STACK row and a licence check — bundling it would have made a fixture ticket fail for toolchain reasons. It also has **no dependencies**, because building a ROM does not require being able to run one, which makes it the right place to start the phase and de-risks everything after it. **TWO PHASE-ENTRY FINDINGS, verified rather than assumed.** (a) **The test artifacts are already fetchable** — `singlestep-65816`, `singlestep-spc700`, `gilyon-snes-tests`, `undisbeliever-snes-test-roms` and `peterlemon-snes` are all in `tests/rom-manifest.toml`, three already fetched locally. This phase is NOT blocked on an unobtainable artifact the way W5-02a's Nova profile was, which was the assumption most likely to be wrong. (b) **The SPC700 IPL boot ROM needs a ruling before W6-04a is claimed:** 64 bytes of Nintendo code against project law 5's "no ROM bytes in git". Three options with trade-offs are recorded on W6-04a — HLE the handshake, fetch it hash-verified like an external oracle, or require the user to supply it — and the choice was NOT made here, because it is a decision about what the emulator claims to be rather than a coding detail. `asar` is not installed and there is no `fixtures/snes/`; the precedent to copy is cc65, installed by CI's own apt step and driven by a `build.sh` that pins `rom.sha256` and refuses a mismatch. W5-05 (tagged release) deferred on Brad's ruling — the repo is private and GitHub is code storage, not a distribution channel — with its non-release criteria and the un-executable-on-v0 migration drill recorded for whenever distribution matters.
2026-08-19 W6-06 done — **The SNES toolchain question had a much better answer than the ticket assumed: there isn't one.** D-001 and this ticket both said libSFX, and phase entry assumed asar/libSFX had to be installed and licence-checked before any SNES work could start. Checked rather than assumed: **cc65's `ca65` already assembles 65816** (`--cpu 65816`, with `.p816` and explicit `.a8`/`.a16` width directives), `ld65` links a flat LoROM or HiROM image from a linker config, and **cc65 is already installed in CI** for the NES fixture. No new dependency, no TECH_STACK row, no licence review — the SNES phase was never gated on a toolchain decision. libSFX stays the right answer for RF-Scroller-S (W6-05), which wants a framework's init code, macros and asset pipeline; a cartridge *mapping* test needs one bank, a header and vectors, and that distinction is written into FORMAT.md so W6-05 does not read this as a precedent for avoiding libSFX everywhere. **ONE SOURCE, TWO MAPPINGS** via a `-D` switch, deliberately: the pair is a comparison, not two unrelated fixtures, and a test asserts they share a long common code prefix — without which they could drift into different programs and any later result-block difference would be uninterpretable. Both build deterministically with pinned hashes the script refuses to silently re-pin. **HONEST GAP, recorded rather than glossed:** nothing executes these yet — `rf-snes` is a 15-line stub — so "assert via a golden RAM result block" is delivered as far as it can be. The ROMs write the block (four checks, magic written LAST so its presence certifies the counts beneath it came from a completed run); reading it is owed to **W6-02a** and is now a note on that ticket. The harness test asserts everything short of execution — deterministic build, valid cartridge structure, mapping-only difference, and the protocol pinned against the source so it cannot drift — and says in its own doc that a structural test is not a substitute for running them. **A bug worth not repeating,** in FORMAT.md: the first build put the header at `$FFB0`, the *extended* header; the one a console reads is at `$FFC0`. It assembled, linked, looked fine, and reported its title as "XTURE" — the real title read five bytes into itself. Gate: fmt 0 · clippy 0 · test 0 (**1114 passed / 0 failed**) · plan 0.
2026-08-19 W6-01a HANDOFF — **the 65C816 is built, gated and pushed; its one acceptance criterion is blocked on a decision the manifest defers to this ticket.** Left `in_progress` rather than closed: one criterion, not met, is not done. **BUILT:** `crates/rf-snes/src/cpu/` — the register file with real emulation/native semantics, 24-bit addressing across all sixteen modes, and the core op set (loads/stores, transfers, ALU with decimal, shifts, compares, inc/dec, the stack group, branches, jumps, JSR/JSL/RTS/RTL, flag ops, XCE, REP/SEP, XBA, block moves). 24 unit tests, workspace at **1137 passing**. **Interrupt and vector opcodes return `Err(opcode)` rather than no-opping**, deliberately — they are W6-01b's, and a core that silently executed them as nothing would hand the next ticket something that looks finished; two tests pin it in both directions so "everything is unimplemented" cannot pass. **THE BLOCKER:** `tests/rom-manifest.toml`'s `singlestep-65816` entry has `sha256 = "TODO-490mb-archive..."` and a comment saying the choice — fetch 490 MB per run, or curate a leaner subset — is a "follow-up for the ticket that actually consumes these vectors". This is that ticket, and the manifest is outside its write_scope. **Proposed resolution from precedent, not invention:** the nes6502 vectors already work this way — a LOCAL gate (`scripts/local-gate.sh`, 2 550 000 cases), never fetched by CI (NFR-006), with the result committed as `docs/evidence/local-gate.json`. Applying that shape answers the manifest's own question, because CI does not fetch 490 MB for the simple reason that CI never fetches vectors at all. **The unit tests do not pretend to substitute for vectors** — their module doc says vectors are exhaustive but bad at explaining failures, so these pin the four rules that make this chip not a 6502 (runtime-variable width, emulation-mode forcing, the direct-page-wraps-vs-absolute-indexed-carries pair, and the surviving high accumulator half), so that when a vector fails later one of them says why. Scope amended as a defect fix, recorded: `crates/rf-snes/src/cpu/**` cannot declare itself, since `pub mod cpu;` lives in `lib.rs`. Gate: fmt 0 · clippy 0 · test 0 (**1137 passed / 0 failed**) · arch 0 · plan 0.
- **W6-01a — 65C816 core ops, emulation/native modes, addressing** (2026-08-19, closed): SingleStepTests 65816 vectors wired and green — **4,980,000/4,980,000 cases, 249 of 256 opcodes, both emulation and native mode**. The manifest's deferred "490 MB archive vs curated subset" question had a false premise: upstream is already per-opcode, so the archive artifact/suite are retired and `scripts/fetch-65816-vectors.sh` fetches all 256 opcodes; `scripts/local-gate.sh` runs them as a hard local gate (local-only, NFR-006). The vectors caught six real CPU bugs the 24 unit tests did not — continuous emulation-mode SP pinning, decimal ADC/SBC overflow latched before only the top digit's correction, an `alu_mode` offset table wrong for eleven of fifteen addressing modes (hidden behind a silent catch-all arm), program-bank pointer reads for `JMP/JSR ($nnnn,X)`, page-1 wrap applying to 6502-era stack ops but not the new 65816 ones, and bank-0 wrap for direct-page 16-bit accesses. Excluded, not waived: `$00` BRK plus `$44`/`$54` block moves, whose vectors are cycle-truncated mid-instruction and need W6-01b's master-cycle model. workspace: 1138 passing.
- **W6-01b — 65C816 vectors 100% + master-cycle memory-speed model** (2026-08-19, closed): both criteria. **5,080,000/5,080,000 vector cases across 254 of 256 opcodes, zero unimplemented** — `BRK`, `COP`, `RTI`, `WAI` and `STP` all landed and passed first run, completing the instruction set (the catch-all `Err(opcode)` arm is now unreachable, kept only because a `u8` match must stay exhaustive and the suite discovers coverage from it). `crates/rf-snes/src/cpu/speed.rs` gives the 6/8/12 master-cycle cost by region per EMULATION_CORES.md §3.1, with FastROM as a pure argument; `AccessCost` wraps a `CpuBus` so the model is exercised by real instructions rather than defined and never called, and `peek` is deliberately uncharged so opening a memory viewer cannot change timing. The region table is cross-checked against the independent bit-trick form on **all 16,777,216 addresses** in both FastROM states, and mutation-checked. **Two honest gaps, both recorded where they land:** the vectors' per-cycle traces are still not asserted on — that needs a cycle-accurate executor modelling internal no-access cycles, and is now a note on W6-02a, with the earlier promise in `vectors.rs` withdrawn in the file rather than left to rot — and `$44`/`$54` stay excluded because SingleStepTests hard-caps each case at 100 cycles (measured: 9,999 of 10,000) so every block-move case is captured mid-iteration. **A gate bug was fixed here too:** excluded opcodes were skipped *before* being run, so implementing `BRK` would have shipped it untested while the suite printed green; they are now run and reported, and an assertion fires if an exclusion becomes obsolete. workspace: 1150 passing.
- **W6-02a — SNES bus + LoROM/HiROM + 5A22 extras** (2026-08-19, closed): all three criteria. `mapping.rs` is a pure function so mapping bugs report themselves as mapping bugs; LoROM/HiROM both mapped with undersized-ROM mirroring (the 32 KiB fixture's own reset vector depends on it). FR-CORE-013/035 is propagated from `rf-cart` through `SnesSystem::load` and tested across **twelve chipset bytes covering every named coprocessor family**, not one. 5A22 extras: mul/div with real 8/16-step latency and readable intermediates, NMITIMEN, H/V IRQ with `$4211` acknowledge-on-read, WRAM port reaching all 128 KiB. MDMA: eight channels, seven patterns, `$420B` triggering, 8 master cycles/byte — tested as a unit **and through the wired path with real 65816 code**. **The gap W6-06 recorded is closed:** both mirror-map images boot and report magic + 4/4 checks. **And running them found the LoROM fixture's own check 1 was vacuous** — `ca65` had shortened `lda $008000` to absolute addressing, which resolves through DBR (`$7E` here), so it compared WRAM against ROM and could never have proved the alias it names; HiROM hid it because its banks (`$40`/`$C0`) left `ca65` no short form to pick. Fixed with `f:`, verified by byte-level disassembly and by `hirom.sfc` rebuilding byte-identical to its existing pin. The lesson generalises: a fixture asserting from inside the machine is the strongest evidence available *and* is not self-verifying — an assembler sat between intent and assertion for a whole ticket — so the same aliases are now asserted directly in unit tests too. workspace: 1187 passing; 65816 vectors: 5,080,000 passing (re-verified, no regression).
- **W6-02b — Auto-joypad + interrupt timing: gilyon cputest green** (2026-08-19, closed): both criteria. **gilyon `cputest-full` is green — all 1610 tests, with the ROM writing its own verdict "Success" into VRAM.** Two independent readings on purpose: `test_num` (a zero-page word, which names the failing test on failure for lookup in the shipped `tests-full.txt`) and the ASCII text the ROM writes through `$2118`. `timing.rs` models the frame clock in master cycles (1364/line × 262 = 60.1 Hz, the same arithmetic `speed.rs` pins), vblank at line 225, `$4210` RDNMI clear-on-read, `$4212` HVBJOY, and the ~3-scanline auto-joypad window — which latches on the window's **closing edge**, not whenever idle, since continuous latching would make `$4218` track the pad in real time and hide any error in the window's timing. `$4210` clear-on-read is load-bearing rather than an edge case: without it `wait_for_vblank`'s first loop never exits and the ROM hangs before running a single test. **A documentation contradiction resolved against primary evidence:** gilyon's README documents a `(direct,X)` emulation-mode page-wrap this core doesn't implement, implying a bug — but the SingleStepTests bus traces give **88 discriminating cases, every one reading the high byte from the next page**, and gilyon's own ROM reports Success against this implementation. Two behavioural oracles against one line of prose; a test now pins the verified behaviour and quotes the README so nobody "fixes" correct code later. workspace: 1206 passing; 65816 vectors re-verified at 5,080,000 (no regression).
- **W6-03a — SNES PPU: modes 0/1 + OAM basics** (2026-08-20, closed): both criteria. BG modes 0/1 with per-BG char bases, per-BG 8×8/16×16 tile sizes, all four tilemap geometries, the shared write-twice scroll latches, and **BG3 priority asserted in both directions**; OBJ with all eight size pairs, signed 9-bit X, OAMADDR priority rotation, and both per-line limits. **The two OBJ limits are independent and are tested separately** — a 64-wide sprite costs eight slivers and an 8-wide one costs one, so five large sprites blow the 34-sliver budget while passing the 32-sprite count entirely; a single combined test would pass with either limit implemented alone. `$213E` range-over/time-over gives a second independent reading. **`dropped_by_limit` stays `false` on the SNES path too:** the W1-05a ruling makes `video_scanline` accuracy-exact, so suppressed sprites go out through the `OverlayPixel` channel — which means the field is now dead on *both* paths, flagged as an open question for whoever owns it. **A bug I introduced and caught:** wiring the PPU left two VRAM buffers (the `$2118` port filled the bus's, the renderer read the PPU's) — all 104 unit tests and gilyon cputest still passed, since they poke VRAM directly or only ever write it; the symptom would have been every game drawing a black screen, first noticed in W6-03b. VRAM is now single-sourced, with an end-to-end test. workspace: 1221 passing; 65816 vectors and gilyon cputest re-verified.
- **W6-03b — SNES PPU: first golden frames (PeterLemon subset)** (2026-08-20, closed): golden frames green on the four 2BPP BGMAP tests, one per background layer, in BG mode 0 — each layer exercised independently through real ROM code against a photographic test image. **The blocker dissolved exactly as W6-01a's did:** the manifest's `TODO-network-not-attempted` archive is 240 MB (verified), and is unnecessary — individual `.sfc` files fetch from the pinned commit, so the subset costs four 32 KiB files. **I looked at every frame before pinning its hash, and it mattered twice:** the first attempt produced four identical **all-black** frames that would have hashed consistently forever (these ROMs fade in over 15 vblanks; composition was happening after ~1 frame with VRAM still empty — the runner now waits for the fade semantically), and the "4BPP" ROM turned out to run in **mode 3**, not mode 1, rendering visible garbage — so the runner now *asserts the BG mode is implemented before hashing*, making "pin a wrong picture" impossible rather than dependent on someone noticing. An anti-vacuity test requires the four ROMs to produce four **distinct** frames, since identical hashes would mean the layer under test isn't the one being rendered. workspace: 1221 passing.
- **W6-04a — SPC700 core + ARAM + timers** (2026-08-20, closed): both criteria. **SPC700 vectors 256,000/256,000 across all 256 opcodes, zero unimplemented.** 64 KiB ARAM, `$F1` IPL banking, timers T0/T1 (8 kHz) and T2 (64 kHz) with their 4-bit read-to-clear counters. **IPL ruling taken (HLE — no Nintendo bytes in git *or* in a fetch list), recorded as reversible:** the `$F1` banking mechanism is implemented in full, backed by a clean-room stub; the boot protocol it serves is W6-04b's. The six ALU groups are table-driven off their shared low-nibble addressing family, which reached 237/256 opcodes in one pass; the 19 stragglers were one coherent family (memory-destination `dp,dp` / `dp,#imm` / `(X),(Y)` forms plus `XCN`) whose operand bytes arrive **source first**, opposite to how the mnemonic reads. Writes pass *through* the IPL window into ARAM — looks like a bug, isn't, and is how a boot loader stashes data in the region it executes from. **Found a latent bug in `scripts/validate-arch.sh` (not fixed here — out of scope):** its determinism lint greps for the RNG crate name with no word boundary, so any identifier ending in those letters (`Operand::`) trips ARCH VIOLATION — as did the first comment *explaining* the false positive, since the lint reads comments too. workspace: 1238 passing.
- **W6-04b — CPU↔APU ports + boot handshake** (2026-08-20, closed): all three criteria. `$2140-$2143` ↔ `$F4-$F7` in **catch-up sync, never free-running** — the APU accrues debt per master cycle and is settled *before* any port access, so the CPU can only observe a state the APU actually reached; `peek` deliberately does not catch up, since a debugger reading a port would otherwise advance the machine it's inspecting. A commercial-style init handshake driven by **real 65816 machine code** completes, uploads a byte, and starts the APU at the supplied entry. S-DSP skeleton: BRR decode (all four filters, the range 13-15 collapse-to-sign case, sign-extended nibbles) plus eight-voice mixing. **The W6-04a HLE ruling is now cashed out**, with its consequence stated in the code rather than buried: while the handshake runs the SPC700 does not execute; the uploaded program runs on the real core the moment it hands over. **The counter skip caught my own test:** the transfer counter is an *acknowledgement*, not an index — after byte N the APU expects N+1, so *ending* a block means skipping to N+2; my driver wrote N+1 and the handshake just stored another byte and never finished. workspace: 1253 passing.
- **W6-05 — RF-Scroller-S** (2026-08-20, HANDOFF — criteria 1–2 complete, criterion 3 half-delivered): the fixture builds deterministically from source in CI with `rom.sha256` pinned and verified, FORMAT.md documents the level format/RAM map/toolchain provenance, and **the scripted 5-minute log runs without faults with two independent machines reaching bit-identical reachable state at all 30 checkpoints**. Left `in_progress`: it is not gated as a `.rfreplay`, and cannot be — **`rf-input`'s replay format is NES-only** (`PortLogKey::buttons` is `Vec<NesButton>`; there is no `SnesButton` type), so a SNES button outside the NES 8-bit set — Right is bit 8 — is *silently dropped* on serialisation. Found the hard way: the recorded log diverged at the first checkpoint because run 2 received `buttons == 0`. The emulator was deterministic throughout; the log was lossy. A test pins the gap and fails *with instructions* once SNES support lands. **Deviation flagged:** built with cc65, not libSFX — W6-06 proved `ca65` assembles 65816 and it's already in CI, and this fixture needs none of what a framework offers (init is ~40 lines; the four characters are generated in-source so the build is reproducible from text). workspace: 1256 passing.
- **W7-01 — SNES phase 7 planning ticket** (2026-08-20, closed): phase 7 expanded into **W7-02..W7-13**, with acceptance drawn from `EMULATION_CORES.md` §3.2/§3.3/§3.4 and `TESTING.md`'s gate rows — DMA/HDMA, BG modes 2-6, Mode 7 + HD-Mode-7, colour math/windows/mosaic, interlace/overscan/hires, SNES save states, S-DSP echo/gaussian, the `[mods]` patch engine, PAL timing, AxROM + Action 53, and the PeterLemon/undisbeliever golden breadth. No ticket exceeds 8 points. **One ticket filed that this acceptance did not anticipate: W7-02**, SNES support in `rf-input`'s `.rfreplay` format — found during W6-05, which cannot finish its replay-gate criterion without it, so it blocks an already-open ticket. **A note for whoever edits plan.json next:** its unicode escaping is *mixed*, so no `json.load`/`json.dumps` round trip reproduces it at any `ensure_ascii` setting — a round trip churned 4027 lines before being reverted; the same twelve tickets inserted by targeted text surgery were 296 insertions and zero deletions.
- **W7-02 — rf-input: SNES button set + generalised replay log key** (2026-08-20, closed): `SnesButton` with the `$4218`/`$4219` layout the core already uses (A is bit 7, Right is bit 8), `PortLogKey::buttons` widened to a console-spanning `Button` enum, every SNES button surviving a record→serialize→parse→replay round trip. **Parsing is console-directed, and that's the load-bearing decision:** `A`, `B`, `Select`, `Start` and the four directions exist on *both* consoles at *different* bits, so there is deliberately no `Button::from_name` — the header's `console` field picks the table, and an unknown console falls back to NES because that's what every existing file already decodes as. Backward compatibility is **pinned literally** rather than round-tripped (a round trip would pass even if both sides changed together): the exact NES bytes `P1:A,B,Select,Start,Up,Down,Left,Right` and `|A......R|........|`.
- **W6-05 — RF-Scroller-S** (2026-08-20, closed): criterion 3 completed once W7-02 removed the blocker — the 5-minute log is now gated as a real `.rfreplay`, replayed on a fresh machine with bit-identical state at all 30 checkpoints. The test also asserts the log carries the SNES button table and that replayed buttons equal recorded ones, so a future format regression fails loudly instead of looking like an emulator divergence.
- **W7-14 filed (not fixed): RF-Scroller (NES) goldens have been stale since W5-02c.** Found while proving W7-02's backward compatibility, and verified *not* to be W7-02's doing (stashed the change, and re-ran at the pre-session commit in a worktree). `rom.sha256` last changed in `226b137` (W5-02c); the golden hashes gating it last changed in `3d9607e` (W2-21) — earlier. It hid because the test is `#[ignore]`d and CI runs plain `cargo test --workspace`. **The ticket says diagnose before re-pinning:** frames 1200 through 15000 all hash identically today, which is a static screen, not a scroller.
- **W7-14 — RF-Scroller (NES) goldens stale since W5-02c** (2026-08-20, closed): all four criteria, **diagnosis before re-pinning**. It was never a freeze: the level is 96 raw tile columns, so constant Right walks the player to the end at ~frame 900 and parks him (`player_x` 752, `columns_streamed` 95 — the level's last column and the fixture's own wraparound witness), and the screen legitimately stops changing. **Every golden was rendered to a PNG through the real NES palette and looked at** before being pinned — 655 shows mid-level scrolling, 1200 and 15000 the same coherent end-of-level screen. The five identical hashes are coverage, not waste: spread over four minutes they prove the emulator produces a bit-identical frame from identical state indefinitely, and a new test pins the *reason* so "the screen stopped changing" can't be confused with "the game froze". **The durable fix:** both five-minute replays are now wired into `scripts/local-gate.sh`, and `docs/TESTING.md` gained a "Hidden gates" section naming the class — CI runs `cargo test --workspace`, which skips `#[ignore]`d tests, so a Tier-A gate nothing runs is not a gate. workspace: 1267 passing.
- **W7-03 — SNES PPU: BG modes 2-6 + offset-per-tile** (2026-08-20, closed): all four criteria. Modes 2-6 with their documented depths, offset-per-tile in modes 2/4/6, the `$2130` direct-colour flag, and **ten PeterLemon goldens green, up from four**. 8bpp is four bitplane pairs 8 words apart (not two 4bpp tiles end to end), and it **ignores the tilemap's palette field** since it addresses all 256 CGRAM entries — applying it would fold a 256-colour image into a 32-colour block, which reads as a palette bug rather than a depth bug. Offset-per-tile *replaces* a column's scroll: modes 2/6 read two BG3 entries per column, mode 4 reads one and uses bit 15 — confusing them applies vertical offsets horizontally, a picture that looks almost right. **`32x64` and `64x32` hash identically, and that needed proving rather than explaining away:** a new test scrolls both a screen right, where the geometries genuinely diverge, so "they look the same" can't be confused with `tilemap_size` never being read. Every new golden was looked at first — the 8bpp ROMs render a detailed castle scene, TileFlip a perfectly symmetric seamless pattern. workspace: 1277 passing.
- **W7-04 — SNES PPU: Mode 7 + HD-Mode-7** (2026-08-20, HANDOFF — criteria 1-3 complete, criterion 4 partial): the 8.8 matrix with its shared write-twice latch, 13-bit signed centre registers, the 1024×1024 **interleaved** playfield (tilemap in even VRAM bytes, characters in odd bytes of the same words), all four screen-over behaviours, the `$2134-$2136` multiplier, sprites composing over mode 7, and HD-Mode-7 internal resolution. **RotZoom is pinned and was verified by eye** — a racing track with road, sand and red/white kerbing. **A disconnected pipeline of my own making:** `$2134-$2136` was implemented as `product()` and never wired to the bus; RotZoom computes its *rotation matrix* with that multiplier, so reads returned open bus (`$21`, the register address's own high byte) and every matrix element came back as `$2121`, rendering diagonal stripes. It looked like a mode-7 maths bug and wasn't — found by tracing the actual register writes. **Perspective and StarWars are excluded with evidence**, not waived: Perspective enables four HDMA channels (`$420C` = `$0F`) to rewrite the matrix per scanline — that *is* the effect — and StarWars renders fully transparent for ~170 frames with a static matrix, NMI off, CPU looping at `$00:8269`. **The board didn't record that W7-04's fourth criterion depends on W7-07.** workspace: 1285 passing.
- **W7-07 — SNES DMA/HDMA** (2026-08-20, HANDOFF — criteria 1-3 complete, criterion 4 blocked by design): the full HDMA table walker — per-frame init latching HDMAEN, line-counter reload with the repeat flag, the `$00` terminator, indirect mode through the `$43x7` bank, eight independent channels, master-cycle cost — plus a pattern-5 fix (it *alternates* between two registers). **The real work wasn't in the acceptance: per-scanline register latching.** §3.3 specifies each scanline composes from state "latched at line start"; until HDMA existed that was indistinguishable from using the frame's final values. The first wiring made Perspective *worse* — a coherent flat track became uniform sand, because all 224 lines composed from the last line's matrix. `Ppu::line_state` now latches the mode-7 matrix, BG mode and per-layer scroll per visible line. **That unblocked W7-04's Perspective golden**, now pinned and verified by eye: a ground plane receding to a horizon. RotZoom's hash is unchanged — the control. **Criterion 4 is not achievable with a scanline-composed PPU:** all 18 undisbeliever DMA/HDMA ROMs execute but none leaves forced blank in 12M instructions; they're per-*dot* timing tests, and §3.3 states the v1 PPU is "scanline-based … per-dot deferred". Recommend moving that criterion to a per-dot ticket. workspace: 1295 passing.
- **W7-05 — SNES PPU: windows, colour math, mosaic** (2026-08-20, HANDOFF — criteria 1-3 complete, criterion 4 unsatisfiable as written): windows WH0-WH3 with per-layer enable/invert, all four combiners, `$212E`/`$212F` mask gating; colour math `$2130-$2132` with add/sub/half and the four clip/prevent modes; mosaic `$2106` wired into the fetch so it actually blockifies. **The combiner only matters with both windows enabled** — with one, all four agree, which is why hard-coding OR passes most content; the test drives four x-positions against all four combiners with a counter-test. **Colour math collides with law 4, and the split is recorded rather than fudged:** it produces an RGB value that need not exist in CGRAM, but cores emit *indexed* pixels — so clip-to-black runs on the indexed path (black *is* index 0) and is asserted there, while the add/sub/half arithmetic is implemented and unit-tested in RGB but **cannot enter the pixel stream**. Carrying a sub-screen across `CoreSink` is an `rf-core-api` contract change; without it colour math can never be verified by a golden frame. **Criterion 4 names ROMs that do not exist in the pinned archive:** the undisbeliever 20210217 archive holds 29 `.sfc` files, all `hdma-*`, `hdmaen-*`, `inidisp-*` or `scpu-a-dma-bug-*` — no window ROM, no gradient ROM. workspace: 1308 passing.
- **W7-08 — S-DSP: echo, gaussian, ADSR/GAIN** (2026-08-20, HANDOFF — criterion 1 complete, 2 and 3 blocked): Gaussian interpolation, ADSR/GAIN envelopes, echo with its ARAM ring buffer and 8-tap FIR, pitch modulation and the noise LFSR, all wired into the mixer. **The unity-gain test earned its keep immediately** — a kernel whose taps don't sum to a constant changes *volume with pitch*, so a sustained note swells as it bends; my first table summed to 4080 and the test caught it on the first run. The kernel is now a cubic B-spline (a partition of unity by construction) plus an exact integer correction: fractions `f` and `255-f` read the *same* four indices, so there are 128 independent sums and the correction loop runs to 128, not 256. Named honestly as a bell-shaped kernel of the same family as hardware's, **not** the S-DSP's exact ROM table. **Criterion 2 is blocked on a real deadlock — with good news attached:** gilyon's `spctest.sfc` shows the **HLE boot handshake completes with a real commercial-style ROM** (boot reaches `Running`, the APU executes uploaded code), the first end-to-end validation of W6-04b — but the two processors then deadlock, the 65816 spinning at `$00:818E` and the SPC700 looping `$0306`-`$0309`. That's a post-boot port-protocol bug, not a DSP one. **Criterion 3 has no material:** no SPC set is designated anywhere and no reference audio exists. workspace: 1322 passing.
- **W7-11 — NES mappers: AxROM (7) and Action 53 (28)** (2026-08-20, HANDOFF — criteria 1-2 complete, 3 has no material): AxROM already existed (added at Brad's request during W2), so the work was **Action 53 (mapper 28)** — implemented, wired into the factory, added to `SUPPORTED_MAPPERS`, 12 unit tests. **It needed a bus change:** mapper 28 is the first with a register *outside* `$8000-$FFFF` — its select latch is at `$5000-$5FFF`, which `NesBus` dropped as open bus. Added as `Mapper::cpu_write_expansion` with a **default no-op**, so the other six mappers are byte-for-byte unchanged. **The spec was fetched from nesdev, not recalled** (law 2) — the banking arithmetic isn't guessable. Two details separate this from plain UNROM, both tested: a **fixed bank temporarily forces the outer size to 32 KiB** (letting mode 3's fixed `$C000` be bank 1/3/5/7 of a 128 KiB game, not just the last), and while 1-screen, **mirroring bit 0 is writable from three registers** — but D4 is *ignored* under H/V mirroring, which is the obvious bug and only shows on games doing both. **Criterion 3 has no material:** there is no mapper-28 test ROM in the manifest, TESTING.md, or anything fetched. Also flagged: the "~96%" figure is FR-CORE-027's own claim, and Action 53 is a *homebrew* multicart, so commercial coverage is unlikely to move much. workspace: 1335 passing.
- **W8-01 — Advanced-enhancements planning ticket** (2026-08-20, closed): phase 8 expanded into **W8-02..W8-12** — rewind, video recording + screenshot polish, gamepad UI navigation + accessibility, SNES widescreen per-BG policies, HUD separation, loading fast-forward, smooth-camera + room-stitching, the design-first frame-interpolation experiment, the AI upscaling cache + pack format, the HD-pack loader with Mesen identity and hires.txt import, and translation/accessibility overlays. **Two phase-7 tickets were filed here too, because they block *open* work:** W7-15 (per-dot PPU timing) unblocks both W7-07's and W7-05's undisbeliever criteria, and W7-16 (a `CoreSink` sub-screen channel) unblocks colour-math verification *and* answers the `dropped_by_limit` question W6-03a raised — the same missing mechanism is behind both, so they're one ticket. **Acceptance was written against artifacts that exist**, deliberately: five phase-7 tickets stalled on criteria naming ROMs absent from the pinned archive, an SPC set designated nowhere, and a mapper-28 test ROM that doesn't exist. The implementation landed in every one; the acceptance is what blocked. Hard-won lessons are cited on the tickets that will hit them — W5-04's white-PNG capture bug on W8-03, W4-09's zero-accessible-nodes finding on W8-04.
- **W8-02 — Rewind** (2026-08-20, closed): all three criteria. `rf-state/src/rewind.rs` implements SAVE_STATES.md §4's ring of delta-compressed snapshots (XOR + zstd), configurable interval and depth, **off by default** since §4 is explicit the memory cost is real. **The delta direction is the design decision:** the obvious reading — XOR against predecessor, reconstruct *forward* from a base — doesn't survive ring eviction, because dropping the base makes every chained delta unreadable. Storing deltas the other way (keep the live state uncompressed, each entry is the XOR to the *next*, rewind walks backwards since XOR is its own inverse) means eviction costs nothing but depth. **Criterion 2 in executable form:** a reference machine runs 300 frames straight; a second rewinds 100 and replays forward, compared **byte for byte**. **Criterion 3 measured, not estimated:** 64 snapshots of a 4 KiB machine cost 4,608 bytes vs 266,760 whole — **57.9×**, printed by the test. Deliberately not here: the input-replay half (rf-state owns no machine) and §5's hold-key scrub UI. workspace: 1343 passing.
- **W8-03 — Video recording + screenshot polish** (2026-08-20, closed): all three criteria. **The backend decision FRONTEND_UI.md §5 left open ("ffmpeg sidecar or gstreamer TBD") is taken, and it's APNG** — because APNG is PNG plus three chunk types, so it reuses this workspace's existing dependency-free stored-deflate encoder wholesale. That's exactly W3-04's reasoning for writing that encoder rather than adding a `png`/`image` crate, applied one step further; a sidecar would depend on an external binary, gstreamer on a native dep with a licence review. Plays in browsers, Preview, and ffmpeg/mpv. **The honest cost, stated up front:** frames are uncompressed (~`w*h*4` each; a 64×64 30-frame sample is 495 KB), so `estimated_bytes` reports size as it accrues and `with_limit` stops *before* filling a disk. **Criterion 3 said inspect the output, so every test does** — frame count read from the file's own `acTL`, chunk order asserted literally (get it wrong and a viewer shows *one frame*, which looks like "captured one frame" rather than a broken file), sequence numbers checked gapless, and a sample fed to an **external decoder** then rendered and looked at. One test ties the halves together: frame 0 of a recording must encode byte-identical `IDAT` to the still screenshot of the same image. Extension is `.png` on purpose — an APNG *is* a PNG and degrades gracefully. workspace: 1355 passing.
- **W8-04 — Gamepad UI navigation + accessibility** (2026-08-20, HANDOFF — model and harness complete, app-wide wiring remains): `ui_nav.rs` (11 tests) + `gamepad_nav.rs` (5 accessibility-tree tests). **It drives egui's focus system rather than replacing it** — egui's focus is what AccessKit reports, so it's what a screen reader *and* the headless harness both see; a parallel model would have been more code, invisible to the tree, and would have drifted from keyboard behaviour. `Back`/`Menu` deliberately produce **no** key event, since forging an Escape would also reach widgets that handle Escape themselves. **Auto-repeat has a test per failure mode:** repeating every frame makes a list uncontrollable, repeating from the first frame makes one tap jump two entries, activation must *not* repeat (scrolling a list vs. launching thirty games), and a pad unplugged mid-hold must not scroll forever. **W4-09's two traps are guarded explicitly:** the harness runs at 1600×1000 because zero nodes render at the default size, the label test requires ≥3 interactive nodes so it can't pass vacuously, and the fixture uses `selectable_label` since a plain label is reachable by neither gamepad nor screen reader. Reachability walks the *whole* order requiring every entry visited — an order that skips one is exactly the unreachability bug. **Remaining:** routing app.rs's own surfaces (mechanical but touches every window), and §6's contrast/UI-scale theme items. workspace: 1371 passing.
- **W8-07 — Profile-declared loading fast-forward** (2026-08-20, closed): all three criteria. `rf-enhance/src/loading.rs` decides pacing from `[loading].wait_loops` (PC + condition), off by default, every window ledgered by the profile author's own label. **It cannot alter simulation because it's given no way to:** `FastForward` owns no machine — read-only probe in, `Pacing` decision out. But *almost structural* isn't a test, so the acceptance drives a real deterministic machine through identical input twice, enabled and not, requiring **byte-identical** end states. **The determinism test caught a real semantic bug on its first run** — and precisely the one this module's own doc had predicted: `until = { addr, equals }` means "wait *until* addr equals this", so the wait runs while it does **not**. My first version compared with `==` and flagged exactly one frame: the one the wait *finished* on (1 unpaced frame instead of 30, and it was the last, not the first). The doc turned out to be describing the bug rather than guarding against it. **Anti-vacuity matters more than usual here:** "enabled and disabled runs match" is trivially true if the enabled run never fast-forwarded, so the test also requires a non-zero unpaced count. workspace: 1383 passing.
- **W8-10 — AI upscaling cache + replacement pack format** (2026-08-20, HANDOFF — criteria 2-3 complete, criterion 1 partial): `rf-ai` was a 15-line stub; it now has the replacement-pack manifest, the FR-AI-002 `(rom, asset, model, settings)` cache key, all-or-nothing validation, and §6's animation-set grouping. 20 tests. **One format for AI and artist packs** — what produced the pixels is *one field*, so both validate through the same path and cache side by side. **The palette is part of an asset's identity:** the same tile bytes under two palettes are two different pictures, and keying on pixels alone gives the classic HD-pack artefact where a recoloured enemy wears its sibling's skin. **Criterion 3 is all-or-nothing** — a mismatched pack is refused *whole*, because half-applied means the player can't tell which pixels are the game's; every fault is reported at once so an author fixes them in one pass. **A detail that would have silently grouped nothing:** the position test needs slack — a walking character moves a pixel or two per frame, so zero tolerance would split every walk cycle into single-frame sets, producing exactly the per-frame packs the feature exists to avoid. **Criterion 1 still owes the inference half:** a local ONNX runtime (`ort`) is a TECH_STACK row + licence review + model artifact — a dependency decision on the scale of the wgpu and egui rows, and outside this ticket's write_scope. workspace: 1402 passing.
- **W9-01 — Modding/profile-ecosystem planning ticket** (2026-08-20, closed): phase 9 expanded into **W9-02..W9-08** — profile editor GUI, wasmtime component tier + capability sandbox, SDK docs and compiled examples, the community distribution format with its intake CI, Mesen HD-pack import, the documentation site, and the second and third game profiles. Export tools are folded into the editor rather than filed separately: same surface, same data, and splitting them would create two tickets that can't be worked independently. **ROADMAP P9's exit criterion is quoted onto the ticket that owns it** — "a third party ships a profile + pack + script without touching Rust or asking us questions" — and W9-07/W9-04 require every code sample to be *compiled or executed by CI*, because documentation that isn't compiled goes stale silently (this repo has already seen that with §3.3's superseded `dropped_by_limit` line). **Two tickets carry explicit check-before-claiming warnings**, since phase 7 lost five tickets to criteria naming things that didn't exist: W9-03 (wasmtime TECH_STACK row + licence review first) and W9-06 (confirm a real Mesen pack is obtainable and licence-clear first).
- **W9-02 — Profile editor GUI** (2026-08-20, closed): all three criteria. `retroforge/src/profile_editor.rs` (headless, 9 unit tests) plus the editor pane in the author workspace and a kittest end-to-end test that creates, breaks, fixes and saves a profile through the real widgets. **The text buffer is the single source of truth, deliberately:** a typed model behind the form fields would be a second writer for one file, and the moment the author types into the text pane the two disagree with no way to see which wins on save. **An emitter built from `schema.rs`'s Rust field names would have emitted `ty = "u16"`** — the wire name is `type`, via a serde rename — and `ty` is not a hard error but an unknown-key *warning*, so criterion 2 would have failed quietly. One pinned skeleton template with wire names, checked by a test that runs the real loader and asserts zero warnings. **Validation is `loader::load_str` itself, never a copy:** the pane cannot drift from what the loader will say, and Save runs the same check before touching the filesystem. **Criterion 3's real content is the file, not the message** — the tests assert a refused save creates no file and leaves an existing one byte-identical, since a diagnostic-equality assertion alone is `f(x) == f(x)` and passes forever. **The panel's old `return` when no profile matched had to go:** a profile editor that needs a profile before it opens cannot create the first one. Mutation-checked — enabling Save unconditionally fails the harness test. **Honest limit recorded in the module doc:** the loader is fail-fast, so the pane shows one error at a time, and warnings only exist on the success path. workspace: 1412 passing.
- **Board unblock ruling** (2026-08-20, Brad): the four rulings that gated all 17 remaining tickets. **wasmtime Tier 2 is authorised** (TECH_STACK.md:34's "only when third-party demand is real" declared met) — W9-03 gets the row, the licence pass and the WIT/capability sandbox. **`ort` inference is authorised** — W8-10's criterion 1 gets the real pipeline; no model weights in git, fetch-and-pin like the ROM and vector fetchers. **W9-08 takes both options** — `room_grid` gets implemented (example-mode7 has declared it since W4-02 while decoding nothing) with a fixture that exercises it, AND profiles for documented commercial titles are permitted, with law 5 (no ROM bytes, no titles in engine code) and NFR-011 clean-room provenance still absolute. **W7-05 and W7-07's criterion 4 are amended to artifacts that exist**: the GitHub contents API at the pinned PeterLemon commit 350b394e lists `PPU/Window/{WindowHDMA,WindowMultiHDMA}`, `PPU/Mosaic/{Mode3,Mode5}` and `PPU/HDMA/{WaveHDMA,RedSpaceHDMA,RedSpaceIndirectHDMA,Mode7HDMA}` — **the ROMs both tickets wanted were in the other pinned source all along**, not missing from the world. The undisbeliever per-dot set stays W7-15's and colour-math goldens stay W7-16's, both of which already exist. 5 tickets unblocked, 12 more freed transitively.
- **W7-05 — SNES PPU: windows, colour math, mosaic** (2026-08-20, closed): criterion 4, against the amended acceptance. The ROMs the original criterion wanted were never in the undisbeliever archive it named — they were in the **already-pinned PeterLemon source all along**, found via the contents API at the same commit the fetcher has always used. **Looking at the frames changed three of the four outcomes.** (1) **Windows and mosaic were not latched per scanline**: W7-07 latched the mode-7 matrix, BG mode and scroll and stopped there, so WindowHDMA masked an identical 28 pixels on all 224 lines — an HDMA window rendered as a constant band, measured before and after. Fixed in `latch_line`, and unit-tested in `tests::ppu` so an `#[ignore]`d golden is not the only cover. (2) **MosaicMode3's golden would have been vacuous**: it settles with `$2106` at size 1 — mosaic *enabled* and doing nothing. The size is not on a timer; probing all twelve buttons showed **L and R alone drive it**, so the harness now holds R and captures at size 8. (3) **A latent i32 overflow in the mode-7 transform** that panics a debug build on legitimate registers — Perspective's line 0 gives `a * cx_fixed = -2,684,354,560`. No picture changes, because those samples fall outside the playfield whether the product wraps or not, which is exactly why a golden could be pinned over it. **MosaicMode5 is excluded, not pinned**: mode 5 is hi-res 512 and this PPU has no hi-res path, so it draws a half-width character on backdrop grey — its mosaic is correct, the mode it is drawn in does not exist yet. **W7-17 filed** to own hi-res. Every previously-pinned hash is byte-identical, which is the control. 15 goldens green; workspace: 1413 passing.
- **W7-07 — SNES DMA/HDMA: edge cases and the HDMA table walker** (2026-08-20, closed): criterion 4, against the amended acceptance. **WaveHDMA** (per-line `$210D` scroll → a rippling water surface) and **Mode7HDMA** (BG mode switched mid-frame → sky, sun and trees above a mode-7 ground plane) are pinned, each rendered and looked at. **The RedSpace pair is excluded, and the reason is the interesting part: their HDMA is verifiably correct.** The trace shows `$2121 ← $00`, then `$2122 ← $1F, $1E, $1D` — one step every 7 lines, 32 steps over exactly 224 — a red gradient down the screen, and the indirect variant dereferences its pointer to the identical values, which is **direct evidence that criterion 1's indirect-mode bank register works**. But these demos draw *nothing but the backdrop*: VRAM is legitimately empty, the CPU parks in a one-instruction loop at `$00:818B` with NMI off, and every pixel of the frame is palette index 0. This suite hashes palette **indices**, so a per-line CGRAM gradient is invisible to it by construction — the same index-vs-colour boundary that keeps colour math out of the pixel stream (law 4), not a defect. Pinned instead as a unit test that needs no fetched ROM, and **noted on W7-16**, which owns making colour-domain output reachable: per-line CGRAM is not a test-only concern, it is how real games do sunsets and water. 17 goldens green; workspace: 1414 passing.
- **W7-06 — SNES PPU: interlace, overscan, hires modes 5/6** (2026-08-20, HANDOFF — criterion 1 delivered, 2 and 3 blocked on W7-16): `$2133` SETINI is fully decoded, with every bit asserted **independently** — bit 1 is OBJ V-direction and bit 2 is BG V-direction, and swapping them gives a PPU that resizes sprites when a game asks for 239 lines. Overscan drives the frame's visible-line count and moves the vblank boundary with it. **The counter-intuitive half is what got pinned**: overscan does not lengthen the frame — 262 lines either way — it takes 15 lines *from* vblank, so turning it on makes vblank **shorter**, and a vblank DMA routine that was comfortable at 224 lines starts writing VRAM during active display at 239. **Criteria 2 and 3 cannot be built in this crate, and the reason is one fact from fullsnes**: both routes to 512 dots are *sub-screen* effects. Pseudo-hires is "SHIFT SUBSCREEN HALF DOT TO THE LEFT"; true hires in modes 5/6 works because "the main/subscreen pixels are rendered as half-pixels of the high-resolution image". A core that composes one screen and emits indexed pixels (law 4) can produce the main screen's half-dots and nothing more. **All six PPU/Interlace ROMs turn out to run in mode 5** — checked, not assumed — so criterion 3 falls to the same cause, and `InterlaceFont` makes it unmistakable: its whole point is sharp hires text, and every glyph renders shredded with alternate columns gone. `InterlaceMoogle` hashes byte-identically to `MosaicMode5`. All six are fetched and excluded with evidence, ready as W7-16's acceptance material. **W7-17 was withdrawn as a duplicate** of this ticket's criterion 2 — it was filed during W7-05 without checking for an existing owner. workspace: 1418 passing.
- **W7-09 — SNES save states: .rfstate chunks for the SNES core** (2026-08-20, closed): all four criteria. `rf-snes/src/state.rs` defines nine regions written through `rf-core-api`'s `StateWriter` — the core never imports `rf-state`, which `validate-arch.sh` forbids — and `retroforge/src/snes_save_state.rs` owns the region-to-tag table, "the whole of what this module knows that neither crate can". ARAM rides in `APU_` and the eight DMA channels in `CPU_`, since SAVE_STATES.md §2 defines nine core tags and neither has one of its own. **The test design is the substance here: the obvious roundtrip check is circular.** Hashing the save payload cannot test the save payload — a field missing from serialisation is missing from the control's hash and the subject's alike, so they agree however wrong the restore was. That was proved, not assumed: deleting the DSP echo ring left every test green. The fix is to compare **observable output** (rendered scanlines and mixed audio, produced by the emulator rather than by the save format), plus a latch test that completes a pending write *after* restoring — the only way to see a field whose effect lands on the next write, and it catches a dropped mode-7 latch turning $01C0 into $0100. Mutation-checked four ways. **A finding for W7-08 came out of it: the S-DSP is wired to nothing** — `$F3` (DSP data) has no write arm at all, and `Dsp::mix` is called only from tests, so an SPC700 program cannot program a single DSP register and a running machine is silent. Same disconnected-pipeline class as W6-03a's two VRAM buffers and W7-04's unwired `$2134-$2136`. workspace: 1422 passing.
- **W7-12 — Profile [mods] patch engine: ledgered and off by default** (2026-08-20, closed): all three criteria. `rf-enhance/src/mods.rs` is the engine (declared patches, enable/disable, ledger, apply/revert) and `retroforge/src/mod_chunk.rs` is the `PROF` chunk plus the reconciliation policy. **Law 6 is mechanised rather than documented**: `from_profile` starts with an empty enabled set whatever the profile declares — there is deliberately no `enabled` field in the schema for a profile to set — and `is_accuracy_mode()` is *derived* from the enabled set rather than stored beside it, because a stored flag can disagree with reality and this is the one flag that must not. **The asymmetry worth knowing**: a state with **no** `PROF` chunk loaded into a session **with** mods on is a mismatch too, not a pass. The missing chunk means an unmodified machine took it, so the RAM is innocent and the code is not — that direction is the one most easily missed, and it has its own test. `apply` validates range *and* overlap across the whole set before writing a single byte, since a half-applied set leaves an image that is neither the cartridge nor the mod; overlapping patches are refused naming both ids rather than resolved last-writer-wins, which would make `revert` order-dependent. Mutation-checked throughout: mods-on-by-default fails three tests, and skipping the range check, the overlap check, the trailing-byte check or the no-`PROF` asymmetry each fails its own. `profiles/nes/rf-scroller-demo` already declared a `[[mods.patch]]`, so the wiring is tested end to end from real TOML on disk. workspace: 1440 passing.
- **W7-13 — PeterLemon + undisbeliever golden-frame breadth** (2026-08-20, HANDOFF — criterion 1 largely delivered, criterion 2 on W7-15, HiColor on W7-16): **the real result is a bug this ticket found: every rendered frame was one scanline low, and eleven pinned goldens had been pinned over it.** It was found by comparing against PeterLemon's own shipped reference `.png` files rather than by eye — `Rings` matched its reference at **100% with a one-line offset and 79% without**, and `8x8BG1Map2BPP32x328PAL`, pinned since W6-03b, did the same at **100% vs 85%**. Two ROMs, two BG modes, one answer. fullsnes confirms the cause: the V counter runs 0-261 with "1-224 … visible on the screen", so line 0 is vblank and the picture starts at line 1, with a BG row fetched as `vofs + L` for hardware line L. `Ppu::render_scanline` now converts its 0-based visible row to a hardware scanline once, at the single point where that conversion belongs. **All 17 goldens re-pinned, and seven are now verified pixel-exact against the author's reference screenshots** — the four 2BPP maps, 4BPP, TileFlip, Rings and GreenSpace — so the suite is no longer merely self-generated. The animating demos can't be compared that way, since the shipped screenshot is a different frame of an animation. `Rings` and `GreenSpace` are pinned; the three `Blend/HiColor` ROMs are excluded with probe evidence (mode 3, colour math `enable=0x21`, `use_subscreen=true`; Myst's sky renders flat yellow instead of a gradient — recognisable-but-wrong, the most dangerous thing to pin). **This is why an eyeball check couldn't catch it: a picture one row low looks entirely correct.** workspace: 1440 passing.
- **W7-15 — Per-dot SNES PPU timing** (2026-08-20, HANDOFF — criteria 2 and 3 delivered, criterion 1 not started): **this ticket's premise was wrong, and the correction is the result.** Its own note said "this is the deferred upgrade, not a bug hunt" — it was a bug hunt. `Cpu::step` returned immediately while `stopped` (WAI/STP) without touching the bus, so a halted step cost **zero** master cycles. WAI waits for an interrupt; every interrupt this machine raises comes from the raster; the raster only moves when master cycles are spent. **The CPU was waiting for a vblank that could never arrive.** Measured before the fix: `hdmaen_latch_test` ran 3,000,000 instructions and advanced the clock by **6,840** master cycles — still on frame 0, still in forced blank. Charging one internal CPU cycle per halted step makes **17 of the 20 ROMs leave forced blank** and render their test screens. Two closed tickets (W7-05, W7-07) had recorded this exact symptom and read it as a per-dot *rendering* limit; it was a frozen clock, and the mistake was mine in both. **Criterion 3 holds**: all 17 PeterLemon goldens and 198 unit tests unchanged. Criterion 2 pins two ROMs and excludes one — and the pinning measures what remains: `hdma-2100-glitch` and `hdma-21ff-glitch` **hash identically**, because they differ only in the per-dot behaviour of a mid-scanline `$2100`/`$21FF` write. When criterion 1 lands those two must diverge, which is the cheapest available measure of the work left. workspace: 1441 passing.
- **W7-16 — rf-core-api: a sub-screen channel so colour math can reach a renderer** (2026-08-20, closed): all four criteria. `CoreSink` gains a **third channel** — `sub_scanline(y, &[SubPixel], fixed_color)` — modelled exactly on `overlay_scanline` and defaulted to a no-op, which is what satisfies criterion 3 *by construction*: all ten existing implementors compile unedited and the 17 goldens are unchanged. `SubPixel` carries `palette_index` + `layer` + `ColorMathOp` + a `fixed` flag, and `$2132`'s fixed colour rides once per **line** because it is a register — an HDMA-written one, so per-line delivery is what a gradient needs. **Law 4 survives the change**: the core says *whether* and *which* operation applies (hardware state — `$2130`'s prevent mode against the colour window, `$2131`'s per-layer enable and its add/subtract/half bits) and the renderer performs the arithmetic, so cores still emit indices only. **Criterion 2's test is the one the ticket said could not exist**: flipping `$2131` from add to subtract now changes an observable, and the same test asserts the main screen is byte-identical across the flip — the W1-05a ruling checked rather than trusted. **Found on the way: `$212D` (TS, the sub-screen layer designation) was not handled at all**, so a game that set it was configuring a screen nothing composed. **Criterion 4: `dropped_by_limit` removed** from `PpuPixel` (85 references across 20 files) — it was `false` at every construction site on both cores, its only reader hashed a constant byte per pixel into the mode-invariant digest, and `rf_debugger::oam` deliberately computes dropped sprites from OAM instead; its real carrier (`OverlayPixel`) already existed. **Two gaps recorded for later**: `rf-snes` implements no `EmulatorCore` and drives no `CoreSink` at all — frames are pulled directly via `render_scanline`, unlike `rf-nes` — so there is no sink call to add this to yet; and `rf-cache`'s canvas-chunk format carries no version field. workspace: 1443 passing.
- **W7-04 — Mode 7 + HD-Mode-7: criterion 4** (2026-08-20, closed): **its own HANDOFF diagnosis was wrong twice over.** That note said StarWars "renders fully transparent… the CPU loops at `$00:8269` throughout. Whatever advances this demo is not yet implemented." Two separate bugs were hiding behind it. **(1) The clock was frozen** — W7-15 found `Cpu::step` charged zero master cycles while halted, so the demo could not advance at all; with that fixed it runs to frame 391+, unblanked, mode 7, VRAM populated. **(2) `M7HOFS`/`M7VOFS` were never wired.** `Mode7::hofs`/`::vofs` existed, the transform read them, and *nothing ever wrote them* — mode 7 has no scroll registers of its own. fullsnes: "Writing to 210Dh does BOTH update M7HOFS (via M7_old mechanism), and also updates BG1HOFS (via BG_old mechanism)", signed 13-bit through a **separate** latch from BG_old. StarWars sets `M7X = M7Y = 512` and scrolls via `$210D`, so with the scroll lost every sample fell outside the 1024×1024 playfield and screen-over made it transparent — **a black frame from a demo that was working**. No mode-7 game could scroll at all. With `hofs = 384` the screen centre maps to the playfield centre and the logo appears over its starfield. StarWars is promoted from excluded to a pinned golden with a semantic capture plan (wait for `mode7.a >= 800`; its first ~170 frames legitimately draw no playfield, and capturing there is exactly what pinned a black frame). **One existing golden changed — Perspective — and it improved**: the track is now scrolled into position rather than sitting at offset zero. RotZoom and Mode7HDMA are byte-identical, which is the control. workspace: 1444 passing.
- **W7-08 re-derived** (2026-08-20, still blocked, sharper diagnosis + one fix): re-checking a blocked ticket's evidence rather than inheriting it found **two** distinct causes behind its "spctest deadlock". **Fixed here: the IPL hand-over never echoed.** The CPU's upload loop is `STA $2140` then `CMP $2140 / BNE` — it spins until the counter comes back, and the jump signal is no exception; `BootAction::Run` carried no echo, so control passed to the uploaded program while the 65816 waited for a byte that would never arrive. Read straight out of spctest's own code: ROM `$8180` is `STX $2142 / STZ $2141 / INC A ×2 / STA $2140 / CMP $2140 / BNE`, and ARAM `$0300` is `MOV $F4,#$00 / MOV $F1,#$00 / CMP $F5,#$01 / BNE` — the SPC waits for port 1 to become 1, the CPU waits for its echo. **Still blocking, and it is a timing bug**: `catch_up_apu` computes `spc_cycles = apu_debt / 21` then runs that many *iterations of one instruction each*. Instructions are not one cycle, so the APU outruns the CPU by 2-5×. Traced directly — on the first `$2140` read after hand-over the SPC has **already** executed `MOV $F4,#$00` on 34 master cycles of debt (1 SPC cycle) when that instruction costs 5, clobbering the echo before the CPU can read it. The root fix is a per-opcode cycle table for the SPC700, which has none at all (`step` returns `Result<(), u8>`; `ops.rs` counts nothing) — squarely criterion 2's "SPC timing suites pass". workspace: 1445 passing.
- **W7-11 — NES mappers: AxROM (7) and Action 53 (28)** (2026-08-20, closed): criterion 3 delivered by building the fixture this ticket's own HANDOFF recommended — **and it immediately caught a real bug the twelve unit tests could not.** Mapper 28 was implemented, unit-tested, added to `rf-cart`'s `SUPPORTED_MAPPERS` and wired into `NesBus::new`'s factory — and `EMULATED_MAPPERS` in `system/cartridge.rs` did not list it, so the gate returned `UnimplementedMapper(28)` before the factory was ever reached and the `28 =>` arm was dead code. **No mapper-28 ROM could load at all.** Every unit test passed throughout because each constructed `Action53` directly; only a real ROM entering through `from_ines_bytes` crosses that line, which is the whole argument for criterion 3 existing. The fixture is 128 KiB in eight banks, built by cc65 exactly as `fixtures/nes/rf-scroller` is, with the ROM gitignored and `rom.sha256` pinning it (law 5). Banks 0-6 are stamped with their own index; **bank 7 holds the code because nesdev's power-up state (mode bits set, `outer = $3F`) puts `(outer << 1) | 1 = 127` — bank 7 of eight — at `$C000`**, so the reset vector has nowhere else to live. The test sweeps all eight banks through the `$5000` select latch and re-checks `$C000` on *every* iteration, because mode 3's fixed half staying put while `$8000` moves is the rule most easily got wrong and is invisible unless something reads it. Reported through the `$6000` protocol with blargg's `$DE $B0 $61` signature, plus a RAM witness so a PRG-RAM aliasing accident cannot read as a pass. Mutation-checked three ways. workspace: 1445 passing.
- **W8-05 — SNES widescreen per-BG-layer policies** (2026-08-20, closed): all three criteria. `rf-enhance/src/widescreen.rs` holds the policies and the decision; `rf-profiles` gains an optional `[widescreen]` table. **Criterion 3 turned out to be already solved by the emulator the criterion names** — which is why reading bsnes-hd's README beat guessing at it. Its `autoHor` / `autoHor&Ver` policies disable widescreen for a background that "spans full width with horizontal position 0", because such a layer is a HUD or a static image and the columns past 256 hold VRAM the hardware never drew. That's a **detection rather than a declaration**, which is what makes it safe as the default for profiles nobody has hand-tuned — and it is bsnes-hd's default, so it is ours. Sprites default to `safe` (drawn only if partly inside the classic area) because bsnes-hd states plainly that "Objects/Sprites will not be visible correctly in the widescreen areas": OAM gives a sprite one X in a 256-wide space, so there is no such thing as a sprite meant to be out there. **Law 6 is structural here**: the default policy set is *disabled*, `decide_all` returns narrow for every layer when disabled so a caller cannot forget to check it, and **a profile cannot enable widescreen** — there is deliberately no `enabled` field in the schema, exactly as `[mods]` gives a profile no way to switch itself on. An unknown policy name is refused rather than defaulted, including `letterbox` from this ticket's own note, since silently reading a typo as "off" hands the author a 4:3 layer and no reason why. Mutation-checked three ways. workspace: 1453 passing.
- **W8-06 — HUD separation (profile-driven + heuristic)** (2026-08-21, closed): all three criteria. **The framing is what made it tractable: a split-screen HUD is not a picture, it is a scroll discontinuity** — the game writes one scroll value for the status bar and another for the playfield part-way down the frame. That is exactly why criterion 2 forbids pixel guessing and names `ScrollWrite` + HDMA: those events *are* the phenomenon, and pixels are only its consequence. `scroll_tracker::compute_bands` already turned those events into bands and left `ScanlineBand::is_hud` permanently `false`, so this module fills that in rather than adding event plumbing. **Criterion 3 turned out to be the trust ladder, not a new mechanism**: D-004's `Shadow` is the default everywhere and means detect-and-record-never-act, so a fresh install cannot have a HUD false positive alter the picture — the verdict goes to the report card, and `Verdict::acted` states which happened instead of leaving a caller to infer it. Three judgement calls, each mutation-checked: **edge bands only** (a mid-screen split is parallax or water, and pinning it would freeze the wrong half of the picture); **three stable frames** before naming a HUD (one frame of "this band did not scroll" is just a paused game, which would grow a HUD on every pause); and **a profile declaration wins outright and acts without the ladder** — it is a human statement, not a heuristic — while the heuristic still runs, because a disagreement here, where somebody checked, predicts being wrong on the next game where nobody wrote a profile. The mutation run also exposed a dead guard, now removed: `std::ptr::eq(candidate, playfield)` could never fire, since a band cannot have a scroll different from its own. workspace: 1461 passing.
- **W8-08 — Smooth-camera and room-stitching experiments** (2026-08-21, closed): all three criteria. **The two features share one problem and differ on the answer**: both show the player something the hardware never produced, but smooth camera *invents* positions between the game's own updates while room stitching *reveals* pixels the game really made, just earlier. They therefore carry different `HonestyLabel`s with an explicit `invents` flag rather than one shared "enhanced" badge, and a test asserts the two disagree on it — blurring that distinction is exactly the dishonesty law 6 exists to prevent. **P8's three exit criteria are met by mechanisms that already existed**, which is what made this care rather than machinery: per-game override knobs are `TrustLadder::pin` (FR-ENH-011 already says "profiles may pin states", and a second override mechanism would only be a second thing to disagree with the first); the labels are carried *by* the feature, so a surface that forgets to show one is a visible omission; and each A-B test asserts **both** that the feature is inert when ungated (law 6) **and** that it changes something when gated (anti-vacuity — "inert" otherwise passes for "working"). Three details worth keeping: interpolation is fixed-point (`alpha` 0..=255, integer lerp) rather than `f32`, because a replay that reproduces only on the same FPU does not reproduce; the first frame returns `None` rather than an invented origin, since treating a missing previous frame as (0,0) slams the camera to the corner; and rooms live in a `BTreeMap` keyed by `SceneId` rather than one merged plane, because two top-down rooms both start at (0,0) and one plane would overlay them — the ordered map also gives a map view a stable order so its own golden can exist. Mutation-checked four ways. workspace: 1467 passing.
- **W8-09 — Frame-interpolation experiment (design first)** (2026-08-21, closed): all three criteria — and **§7 of `docs/design/FRAME_INTERPOLATION.md` DECLINES to implement blending, so no blender exists.** Anyone who greps `interpolation` and finds a shipped module should read this line first: `rf-enhance/src/interpolation.rs` is the **candidacy predicate only** — given two consecutive frames it answers *may this pair be interpolated at all*, from index adjacency, scene identity and palette identity, and returns the scanline ranges outside the HUD bands. It blends nothing and owns no frames. **The decision turns on §3.1, and it is inherent rather than an engineering gap**: interpolating toward frame N+1 requires *having* N+1, so every interpolated stream costs a full frame of input latency — and the alternative, extrapolation, is wrong exactly when the picture changes, which is when it is being watched. This is also the only enhancement whose output is *entirely invented* (`invents: true`): the sprite-limit bypass reveals sprites the hardware computed and dropped, the stitcher reveals pixels the machine really drew earlier, de-flicker reconstructs from OAM snapshots that happened — an interpolated frame corresponds to no machine state at all. Building the candidacy half now settles "is this frame pair safe?" before anyone writes a blender, rather than discovering it from a bug report about cross-fading cutscenes; §7 records three preconditions for revisiting (a latency budget agreed in ms, extrapolation evaluated against real motion, per-region interpolation demonstrated). **The HUD walk carries RF-L-09 at the loop itself**: each pass skips a run of HUD lines *before* taking a run of permitted ones, and that skip is what proves progress — without it a `y` inside a band advances in neither inner loop and the walk spins forever pushing empty ranges. Its absence kernel-panicked this workstation twice on 2026-08-21 (245 GB and 111 GB RSS, two concurrent test runs, 128 GB machine) and is now CLAUDE.md Law 8. rf-enhance: 7 new tests; workspace: 1474 passing.
- **Local-gate evidence regenerated** (2026-08-21): `docs/evidence/local-gate.json` had been STALE for four NES suites (`nestest`, `ppu_vbl_nmi`, `sprite_hit_tests`, `apu_test`) since **W7-11 / `27049cd`**, eight commits back — that commit touched `rf-nes` cores and was not an ancestor of the recorded `retroforge_commit`, so `validate-evidence` had been red across **every ticket closed since**, blocking closes under Law 3 rather than only W8-09's. Regenerated from a clean tree at `33c8745`. **The regenerated file differs from the old one in exactly one line — the `retroforge_commit` — so every suite result is byte-identical**: this was a bookkeeping lag, not a regression hiding behind a stale stamp. Full run: nes6502 2,550,000/2,550,000 cases, nestest 8991/8991 lines, ppu_vbl_nmi 10/10 ROMs, sprite_hit_tests 11/11 ROMs, apu_test 1/1, cpu_interrupts_v2 1/1, plus the 10k-frame determinism double-run, the 65816 and spc700 vector suites, gilyon cputest, the PeterLemon golden frames and both 5-minute replay suites. `tree_clean=true`.
- **W8-10 — AI upscaling cache + replacement pack format** (2026-08-21, closed): all three criteria; criteria 2 and 3 were already delivered 2026-08-20, and this closes **criterion 1's inference half** on Brad's ruling. **The seam is the design:** `rf-ai/src/upscale.rs`'s `Upscaler` trait is the only place a model appears, so the grouping, the FR-AI-002 keying, the sheeting and the all-or-nothing refusal are all written against a trait and tested with **zero ort, zero weights and zero network** — `cargo test --workspace` keeps CLAUDE.md's "no external deps" promise and CI grows no artifact. `NearestUpscaler` is not a placeholder but the reference the tests assert against: exact, integer, bit-reproducible everywhere, which is strictly *more* than the ONNX path can promise. **§6's "coherently instead of per-frame" is mechanised, not paraphrased:** every member of an animation set goes onto one sheet, through a **single** upscale call, and is cut back apart, because upscaling eight walk-cycle frames independently yields eight subtly different characters that flicker between one another in motion — invisible in a screenshot, glaring in play. The sheet is a plain row rather than a packed atlas so the layout is exactly reconstructible from member sizes alone, and `split_sheet` re-derives geometry from the declared `scale()` while the ONNX path **checks that declaration against the tensor the model actually returned** (a silent mismatch would slice every frame at the wrong offset instead of failing). **The honesty finding that neither the ticket nor §6 had addressed:** criterion 1 asks for a pack "reproducible from its inputs", but **float inference is not bit-reproducible** across runtime versions or execution providers, so `model_id` — which names the *weights* — does not pin output pixels. Rather than ship the word unqualified, `Upscaler::provenance()` is folded into the settings map under the **reserved** key `rf.provenance`, and a caller who supplies it is **refused** (being able to set it by hand would let two runtimes share one cache key). A runtime change therefore changes the **key** rather than the pixels behind an unchanged one; `docs/design/AI_UPSCALING.md` §4 states both what is guaranteed and what is not. Two smaller calls: alpha is carried *around* the model rather than through it (these networks are trained on opaque RGB; feeding alpha through one halos every sprite edge), and output floats are **clamped rather than cast**, since `1.02 as u8` wraps a near-white pixel to near-black. rf-ai: 41 tests default, 44 with `--features onnx` (was 21). workspace: 1495 passing.
- **`ort` adopted — dependency decision** (2026-08-21, ticket W8-10): **the newest published `ort` is `2.0.0-rc.13`, a release candidate; there is no stable 2.x.** The mitigation is containment rather than optimism — it sits behind `rf-ai`'s **off-by-default `onnx` feature**, the same posture `cpal` takes behind `device`/`audio` and `gilrs` behind `gamepad`, so a default build never compiles it and CI never sees it. **`default-features = false` is load-bearing, not tidiness:** the default set enables `download-binaries` + `tls-native`, which makes the *build* reach the network for prebuilt ONNX Runtime binaries and resolves **73 crates** including `webpki-root-certs` under **CDLA-Permissive-2.0** — not on `deny.toml`'s allowlist, so it would have required a per-crate NFR-011 exception, and `deny.toml` is **outside W8-10's write_scope**. With `load-dynamic` instead the tree is **20 crates** and `cargo deny --all-features check licenses` passes with **no allowlist change at all**. **The `--all-features` part is the load-bearing detail:** plain `cargo deny list` omits optional dependencies and does not contain `ort` at all, so a check without it would have proved nothing while appearing to pass. `ndarray` deliberately not enabled (`Tensor::from_array` takes a plain `(shape, data)` tuple — verified against the vendored source, not recall), and `load-dynamic` means the runtime is `dlopen`'d at run time, so a missing runtime is a clean error rather than a build failure on a machine that will never run inference. **Brad's STOP condition did not trigger, because no model is shipped, named or fetched:** the pipeline is model-agnostic, so the weights choice is left open rather than made silently.
- **W8-11 — HD-pack loader: Mesen-compatible identity + hires.txt import** (2026-08-21, closed): all three criteria. `rf-enhance/src/hdpack.rs` implements Mesen's `hires.txt` v106 — **verified against its published spec** (tag syntax, `<tile>` field order, the `[name]` bracket condition prefix, the default-tile `Y/N` flag) rather than recalled, because a format that is 95% Mesen loads no existing pack at all and criterion 1's whole reason is *"so existing community packs load"*. **The anti-vacuity device is a hand-written `hires.txt` fixture in Mesen's own syntax that `PackBuilder` never produced.** A round trip over only our own builder's output would prove the builder and the loader agree with each other while both disagree with Mesen — which is precisely the failure criterion 1 exists to catch, and which the ticket's own note framed too narrowly ("a builder whose output its own loader rejects" is the *other* failure). **Matching is three-tier, and that is the spec's rule rather than an optimisation:** exact `(tileData, palette)` → else a `default tile` rule matching `tileData` alone ("matches the tile data, but has no rules matching its palette data") → else `None` and the original is drawn. Tier 2 is what makes palette-keying safe: without it a pack author must enumerate every palette a tile ever appears under, and the ones they miss are exactly how a recoloured sprite ends up half-replaced. Tests pin the ordering in both directions, including that a present exact match beats a default tile. **Unknown conditions load and never match — deliberately against W8-05's refuse-the-unknown precedent, and the divergence is the finding:** refusing would fail criterion 1 (real packs use all twelve condition types, and only `hmirror`/`vmirror`/`bgpriority` are evaluated here), while treating an unevaluated condition as *true* would silently replace tiles the pack author deliberately gated. So malformed **syntax** refuses the file whole, a known-but-unevaluated **condition** loads and is ledgered in `HdPack::unevaluated`, and "the pack loaded and some tiles didn't change" stays distinguishable from "the pack loaded and did nothing". Two smaller calls: `tileData` is a **sum, not a string**, because the spec puts a CHR ROM index and 16 raw CHR RAM bytes in one field and only length tells them apart; and **PNG is out of band by design** — a `<tile>` names an image index and `(x, y)`, nothing here decodes pixels, since adding `png`/`image` to rf-enhance would be a TECH_STACK row outside this write_scope. The builder dedupes on the same identity the loader matches on (a duplicate rule would shadow itself forever, leaving the author no way to see why editing the second did nothing) and assigns tileset slots in key order, so a recording produces the same layout every run. **Stated plainly rather than left to infer: no real community pack has been loaded end to end** — the fixture is hand-written from the spec, and SCOPE forbids third-party assets as gate fixtures, so "existing community packs load" is proven against the *format*, not against a downloaded pack; and `hdpack::lookup` is not yet called from the enhanced pipeline (rf-renderer is outside this write_scope). rf-enhance: 20 new tests. workspace: 1515 passing.
- **W8-12 — Translation and accessibility overlays** (2026-08-21, closed; **scope amended on Brad's ruling**): all three criteria. `rf-profiles` gains `[text]` (`[[text.region]]` + `[[text.entry]]`), `rf-enhance/src/overlay.rs` gains the engine. **The ticket was claimed, released unworked, and re-claimed** — orienting found that criterion 1's "driven by profile declarations" needs the profile schema, which lives in `crates/rf-profiles` and was outside the original write_scope; since `Profile` carries no `serde(deny_unknown_fields)`, a `[text]` table in an in-scope example profile would have been **silently ignored** and the feature would have looked wired while doing nothing. Brad ruled to widen rather than split, adding `crates/rf-profiles/**` and `docs/design/**`. **Criterion 3 drove the schema, not just the engine:** the ledger carries the **original string verbatim**, which is why `TextEntry::original` is stored as text rather than a hash — a ledger that named only the region (`"hud_banner was replaced"`) would satisfy a careless reading of "identifiable in the ledger" and still leave the player unable to read what the game actually said, which is the exact failure the criterion exists to prevent. **Law 6 is structural here rather than disciplinary:** `[text]` has **no `enabled` key** (the same rule `[widescreen]` and `[mods]` follow — a profile describes what a translation would be, the user decides whether to have one), and `Overlays::resolve` returns `Unchanged` **without consulting the table at all** when the mode is `Off`, so a caller cannot forget to check a flag first; that is the shape `widescreen::decide_all` already uses, and forgetting it is precisely how an enhancement leaks into Accuracy Mode. Translation and accessibility are **two `Mode` values rather than one switch**, because a player may want plain-language rewording without a translation; a missing string for the chosen mode leaves the game's own text alone rather than falling back to another language, since showing words from a language nobody asked for and ledgering them as if they had is the same dishonesty one layer down. **A second source of truth was found and fixed, and it is worth knowing about:** adding the serde struct was *not* sufficient — `retroforge-tool profile validate` still emitted `warning: unknown key 'text'`, because `rf-profiles/src/shape.rs` keeps its own key tree for FR-PROF-004's unknown-key warning. With no `deny_unknown_fields`, a table missing from that list deserialises fine and merely warns, which is the original blocker one layer down; both are now in step and a test parses real TOML end to end so the wiring cannot silently rot. **The example lives in `rf-scroller-demo`, not the real profile, because RF-Scroller draws no text at all** — `init_video()` fills HUD rows 0–1 with solid tiles (`$0C`, and `$0B` which is sprite-0's opaque BG collision partner) and the fixture has no glyph set; declaring `[text]` on the real profile would mean inventing strings the ROM never renders, and a profile that lies about what a game says is what this feature's honesty contract exists to prevent. Deliberately absent: renderer/UI wiring (nothing draws the replaced text or shows `TEXT_OVERLAY_LABEL` yet), trust-ladder integration (this is profile-*declared*, not heuristically detected, so there is no detection to ladder), and glyph rendering — fitting a longer translation into a fixed-width HUD box is a real unsolved problem this ticket does not address. rf-enhance: 13 new tests. workspace: 1528 passing. **Phase 8 is now 11/12, with only W8-04 outstanding (blocked, app-wide gamepad wiring).**
- **W9-03 — Plugin SDK: wasmtime component tier + capability sandbox** (2026-08-21, closed): all three criteria, on Brad's 2026-08-20 ruling declaring TECH_STACK's "only when third-party demand is real" condition met. `crates/rf-plugin-sdk/wit/plugin.wit` is the WIT world and `src/component.rs` the host; the crate goes from 16 tests to **42**. **The sandbox is the linker, and nothing is stubbed** — a host interface is linked *if and only if* the manifest grants the matching §2 capability, so an ungranted import is a **missing** import and the component cannot instantiate. There are deliberately no no-op stubs, because a stub is precisely criterion 3's failure mode: the plugin runs, does nothing, and reports success while the user is told a mod is active. Three refusals with distinct diagnostics, and the distinction is about *whose problem it is*: `CapabilitiesNotGranted` lists **every** ungranted capability at once (the author's manifest), `CapabilityNotImplemented` names it (**ours** — their manifest is correct, so telling them "not granted" would send them to fix the one file that is right), and `UnknownImport` covers the unknown case because deny-by-default has to. **Two defects were found in review where shipped code contradicted its own documentation — the same species as W8-12's `shape.rs` finding, and the *third* second-source-of-truth in this project that no compiler checks.** (1) `plugin.wit` was read by **nothing**, while the module doc claimed the exhaustive match caught WIT-vs-enum drift; it does not — that match covers `Capabilities`-field-vs-enum only, so renaming an interface would have turned every plugin using it into an `UnknownImport` with no build failure anywhere. It is now `include_str!`'d as `WIT_WORLD` with four drift tests **including an interface count**, since without the count an interface added to the WIT and not to the enum still passes. (2) `link_granted` registered an **empty instance** for the five unimplemented capabilities, three lines beneath a comment saying that would "make the capability appear granted while doing nothing"; now `Capability::is_implemented()` plus the distinct refusal. Before that fix, `instantiate` — **the tier's only execution path** — had no test at all: all six component tests hit `check_imports`, so the linker could have been broken in any way and everything would still have passed. **Criterion 1 cites `PLUGINS.md` §1, which is a tier table specifying no world**, so the world's shape (one interface per capability, and the single `on-frame` export) is a W9-03 *design decision* recorded as a new §1.1 rather than conformance being claimed. Implemented host-side: `read-memory`, `write-memory` (ledgered — §2's mod boundary), `frame-events`, `scanline-events`; declared but not implemented and refused by name: `read-ppu`, `draw-overlay`, `replace-layers`, `input-bindings`, `filesystem`. Criterion 3 is tested against **real components** built with `wat`, not against the error type's `Display` — a `wat` dev-dependency was added for exactly that, with its own TECH_STACK row. Nothing loads a component at runtime yet (`crates/retroforge/**` is outside this write_scope). workspace: 1554 passing.
- **`wasmtime` adopted — dependency decision** (2026-08-21, ticket W9-03): **`default-features = false` is a licence decision, not a size one.** With default features the tree resolves to **244 crates** and carries two NFR-011 problems: `ittapi`/`ittapi-sys` at **`GPL-2.0-only OR BSD-3-Clause`** (the Intel VTune profiling hook — dual-licensed so BSD-3 is electable under the libzstd precedent, but nothing here profiles), and the whole `icu_*`/`zerovec`/`tinystr` family at **`Unicode-3.0`**, which is off the allowlist outside named per-crate exceptions. With `runtime,cranelift,component-model,std` the tree is **114 crates** and both families are gone, so `cargo deny --all-features check licenses` passes with **no allowlist change** — decisive because `deny.toml` is outside W9-03's write_scope. **Version correction: the mlua row had said "wasmtime 46"; the adopted version is 47.0.4** — 48.0.0 exists but needs Rust 1.95.0 while this workspace pins 1.94, so 47 is the newest resolvable rather than a preference. One alarm checked rather than assumed: `icu_properties@2.2.0` *is* in the workspace graph, but re-resolving with the dependency stashed shows it pre-dates this ticket (the W1-06 frontend stack) and is already covered by the 2026-08-03 exceptions. Unlike `ort`, this is unconditional rather than feature-gated: it is pure Rust with no system library and no build-time network, and a tier existing only behind an off-by-default feature would not be "alongside the Lua tier".
- **W9-04 — Plugin SDK documentation + example plugins** (2026-08-21, closed): all three criteria. `docs/PLUGIN_SDK.md` covers both tiers, written against the API read out of `host.rs`/`sandbox.rs`/`component.rs` rather than recalled — criterion 1 says "against the shipped API rather than an intended one", and this session had already been bitten twice by fixtures written from assumption (an invented `Profile::minimal_for_tests`, and a manifest using `name`/`api_version`/`[capabilities]` when the real format is flat and requires `license` + `provenance`). Two examples live in `crates/rf-plugin-sdk/examples/`: **`lua_player_marker.rs`** (resolve a profile label at load, read memory, draw an overlay) and **`component_capability_refusal.rs`** (**one** component, refused or accepted purely by the manifest beside it — one artifact and two manifests, so it demonstrates the *sandbox* rather than two components). **They are built by the gate that already exists**: `cargo test --workspace` and `cargo clippy --workspace --all-targets` both compile examples, so a doc drifting from the shipped API turns the gate red rather than quietly misleading a reader — the failure this project already hit with `EMULATION_CORES.md` §3.3's superseded `dropped_by_limit` line. **Both were run, not merely compiled**, which is a distinction worth keeping: a compiling example that panics is worse than none. The Lua one draws at (116,84) from a player at (120,88) using `DEFAULT_OVERLAY_COLOR`, reports `state: Running`, and asserts an **empty write ledger** because `write_memory` was never granted; the component one prints `plugin requests 1 capability its manifest does not grant: write-memory`, then instantiates the *same bytes* once granted, then lists the five capabilities declared-but-not-implemented. **Anti-rot has two halves and the ticket named only one.** Criterion 2 catches doc→API drift; the reverse needs its own test, so `docs_examples_exist` asserts every example the doc names is present and `the_sdk_doc_names_every_example_that_exists` asserts the converse — without the second, *adding* an example the doc never mentions passes forever and no reader ever finds it. That is the same vacuity shape as W9-03's WIT interface **count** check. **Stated plainly in §5 rather than left to be discovered: you cannot yet write a Rust plugin, build it, and have RetroForge run it** — nothing in the workspace targets `wasm32-wasip2` and the app shell does not load components, so the tier's contract, sandbox and refusals are shipped and tested while the toolchain and shell wiring are not. An SDK document that omitted that would read as an invitation to a workflow that does not exist. rf-plugin-sdk: 44 tests. workspace: 1556 passing.
- **W9-05 — Community distribution format for packs, profiles and mods** (2026-08-21, closed): all three criteria. `rf-enhance/src/distribution.rs` (16 unit tests), `tests/intake_poisoned_bundle.rs` (5 on-disk tests), the `rf-intake` binary, and `docs/design/DISTRIBUTION.md`. **The load-bearing design decision is that the obvious one is backwards: the allowlist is the guard, and the ROM sniffer is only the diagnostic.** A denylist of ROM signatures cannot work — renaming `game.nes` to `data.bin` defeats an extension check, and a headerless dump (which is most SNES ROMs) defeats a magic-byte check; "looks like a ROM" is not a property anyone can enumerate. So the format is **deny-by-default over member kinds**: a bundle may carry only `profile`, `pack-manifest`, `pack-image`, `mod-patch`, `license` or `readme`, with deliberately **no `other`/`data` variant**, because one would reopen exactly the hole this closes. An arbitrary blob is refused for being **unclassifiable**, not for resembling anything — enforced structurally rather than recognised by a pattern. `sniff_rom` still runs on every member, because it catches the one case the allowlist cannot: a ROM **labelled** as a legitimate `pack-image`. Three poisoned-archive tests cover the ticket's named failure plus both evasions, and the blob test asserts it was caught by the *allowlist* and **not** by the sniffer — if the sniffer were the guard, that file would sail through. **What passing does not mean is stated in the report itself, and a test asserts the wording:** intake cannot prove a bundle contains no ROM data — a submitter can base64 a ROM into a readme and nothing here would notice — so `IntakeReport::summary()` says exactly what a pass establishes (no member declared an uncarried kind; nothing matched a ROM signature) and says plainly that it is **not proof**. An `ACCEPTED` that read as "verified ROM-free" would be the same species of overclaim the project refuses everywhere else. **Licence handling splits three ways, and the last split is FR-PROF-007's easy-to-miss half:** absent → `MissingLicense`; recognised-and-unacceptable (NC, ND, GFDL, GPL/AGPL/LGPL, SSPL/BUSL) → `DeniedLicense` **with the reason**, so an author who wrote `CC-BY-NC-4.0` is told why rather than that nobody has heard of it; anything else → `UnknownLicense`, **refused rather than assumed permissive**, since treating an unrecognised string as acceptable is how a non-commercial asset ships from a project whose licence policy is allowlist-only. Every fault is collected rather than returning the first, so a submitter fixes their bundle in one CI run. `rf-intake <dir>` exits **0 accepted / 1 refused / 2 unreadable** — the third is not pedantry, since a malformed checkout reported as a policy failure sends someone to fix a licence that was never the problem. **Recorded as not-done rather than implied: nothing invokes `rf-intake` in CI** (`.github/**` is outside this write_scope), so "nothing activates without passing" is presently a property of the code path and not of the repository's automation — the check is *available*, not *enforced*. Also absent by design: an archive container (a bundle is a directory) and any verification that `provenance` is true. rf-enhance: 21 new tests. workspace: 1577 passing.
- **W9-06 — Mesen HD-pack import** (2026-08-21, **criteria 1+2 done, criterion 3 BLOCKED** on Brad's ruling): `rf-enhance/src/hdpack.rs` gains `import()`, `Import` and `Unsatisfied`; 27 hdpack tests (7 new). **The pre-claim check this ticket's own note demanded was run, and it failed** — that note exists because W7-05, W7-08 and W7-11 each stalled on artifacts that did not exist, and the same trap was live here: criterion 3 wants "a real community pack imported end to end", but `docs/SCOPE.md`'s game-aware row lists **"third-party assets as gate fixtures" in the OUT column**, community HD packs are derived works keyed to copyrighted games carrying no clear licence (denied by FR-PROF-007 and NFR-011), and this write_scope is `crates/rf-enhance/**` only, so the fetch-and-pin manifest path — which has a `NoLicenseGrantFetchOnly` posture built for exactly this — is unreachable in-ticket. W8-11 hit the identical wall and had already recorded it. Brad ruled: deliver 1 and 2, block 3, and do not fake it against a pack we wrote ourselves. **Criterion 2 turned on one judgement: a partial pack is reported, not refused.** Refusing outright would throw away work the author genuinely did; what is forbidden is applying it *quietly*, because a pack that half-applies without saying so breaks the honesty contract in the most confusing way available — some tiles change, some do not, and the player has no way to tell which was intended. So `Import::Partial` keeps the usable rules usable and names every gap. **Every gap names the tile, not just the file**, since an author with 400 rules needs to know which one: `MissingImage`, `UnevaluatedCondition` (W8-11 ledgers the condition *name*; this names the affected *tile*, which is the actionable half) and `RegionOutOfBounds` (reported with **both** sizes, since a region running off its sheet draws garbage or nothing depending on the renderer). Per the ticket's first note this is the **consumer** of W8-11's tile identity rather than a second implementation — matching still runs through `HdPack::lookup`, and a test asserts the default-tile fallback survives import. workspace: 1584 passing.
- **A pre-existing flaky test found, diagnosed and NOT fixed here** (2026-08-21, during W9-06): `crates/retroforge/tests/mode_invariant_corpus.rs:196` writes its evidence to a **fixed** path under `CARGO_TARGET_TMPDIR` and calls `remove_dir_all` on it at test start, with **no per-process isolation**. Two overlapping `cargo test` runs therefore share that directory, one run's cleanup deletes the other's just-written `replay-slice.rfreplay`, and the reader asserts on an empty string. That is a real defect and it cost this session three red runs: one gate showing `TEST=101` at only 225 tests, and **both** stop-hook failures that could not be reproduced afterwards — each landed while a second `cargo test` was in flight. Evidence: the test passes **6/6 in isolation**, the surrounding gate was green at 1577 immediately before, and the W9-06 edits touched only `rf-enhance` while this test lives in `retroforge` and concerns replay dumps. **Not fixed because `crates/retroforge/tests/**` is outside W9-06's write_scope** — the fix is a per-process suffix on that path, exactly as `rf-enhance/tests/intake_poisoned_bundle.rs` already does with `std::process::id()`. Recorded as **RF-L-10**.
- **W9-07 — Documentation site** (2026-08-21, closed): all three criteria. `docs/site/` is an mdBook covering the three things P9's exit criterion requires a third party to have — the profile format, the pack format and the plugin SDK — built by `.github/workflows/docs.yml` and gated by `.github/scripts/verify-doc-samples.mjs`. **Criterion 3 drove the whole design: the site contains no copied code samples.** Every one is an `{{#include}}` of a file CI already builds — W9-04's two plugin examples, the demo profile `retroforge-tool profile validate` checks, and anchored sections of the design docs. There is **one copy** of each sample and the site quotes it, which makes drift *structurally impossible* rather than merely detectable; compiling a second copy would only tell you later that the two had disagreed. **The first design used line ranges and it was wrong**, in a way worth recording because it is the same failure family as the session's other findings: a range shifts silently when its source document is edited. Writing the verifier caught it immediately in my own draft — `plugins.md` cited lines `243:255` of a 204-line file — so every include became a **named anchor**, and a missing anchor is a hard error because mdBook would otherwise emit the **whole file**, which reads as a formatting slip rather than a broken reference. **The verifier was negative-tested rather than trusted on a green run**: it correctly rejects an inline `rust` block, a nonexistent anchor, and a chapter `SUMMARY.md` never links (that last one is the converse check — a chapter nobody links is a chapter nobody reads, and it rots unnoticed). **Stated plainly because it cannot be verified from here: GitHub Actions does not run in this environment.** The verifier, `cargo build -p rf-plugin-sdk --examples` and the profile validation all pass locally, and `docs.yml` uses only actions `ci.yml` already uses — but `mdbook build docs/site` and the workflow as a whole are **unproven until the first push to main runs them**. Two further gaps recorded rather than implied: there is **no publishing step** (the workflow uploads the book as an artifact; deploying to Pages needs a repository-settings decision, not a code change), and the verifier sits in `.github/scripts/` rather than `scripts/` — this project's conventional home for validators — purely because `scripts/**` is outside this write_scope. workspace: 1584 passing.
- **W9-08 — Second and third game profiles** (2026-08-21, closed on Brad's ruling): all three criteria. The 2026-08-20 HANDOFF had found criterion 1 **unbuildable**: exactly one decoder family existed, GAME_PROFILES.md §2 named three more, and `profiles/snes/example-mode7` had declared `kind = "room_grid"` since W4-02 while decoding nothing. Brad ruled both options — widen scope so this ticket implements the family and authors its fixture, and permit commercial-title profiles from published documentation. Delivered: **the `room_grid` family** (`rf-enhance/src/decode/room_grid.rs`, 11 unit tests), `RoomGridSpec` in both the schema *and* `shape.rs`, two authored fixtures with **published construction rules**, two profiles, and 4 end-to-end tests. **`room_grid` is deliberately a different *shape*, not a second stream decoder:** a 2-D grid of fixed-size rooms with an optional indirection table, so **one room can appear in many cells** — reuse that `metatile_screens` cannot express at all, and the reason room games fit on a cartridge. The two profiles cover **both halves** (indexed and unindexed) with a test asserting they genuinely differ, because two profiles of the same shape would satisfy the criterion's letter while proving one thing; the ticket's own note asks for breadth of format coverage, not count. **The end-to-end test is the load-bearing part, because criterion 3 alone would not have caught the rot this ticket exists to fix**: `example-mode7` loaded cleanly for months while decoding nothing — *loading is not exercising*. So each profile is read from disk, resolved into a `Spec`, and actually decoded against its fixture's bytes, with those bytes **rebuilt from the published rule** rather than read from a file, so a change to `generate.md` turns the test red instead of silently agreeing with it. **Two honesty calls.** `example-mode7`'s `[decode]` section is **removed, not filled in**: once the family existed the declaration stopped being inert and became a live falsehood, there is no Mode 7 fixture with room data behind it, and inventing offsets to satisfy the schema would be inventing facts — a test now asserts the *absence*, so it cannot quietly return. And `[[identity]]` stays a **placeholder** in both new profiles although real hashes were computed and are recorded in comments: these fixtures are level data, not bootable ROMs, and putting a level image's hash into a field meaning "the ROM this profile matches" would be a false claim wearing the costume of a precise one. Recorded as not-done: **GAME_PROFILES.md §2 still does not document `[decode.room_grid]`** (`docs/design/**` is outside this write_scope, so the Rust doc comments are the specification for now), and **no commercial-title profile was authored** — the ruling permits them, but every claim needs an FR-PROF-003 citation the loader enforces, and shipping unverified addresses would be worse than shipping none, so the permission stands unused. rf-enhance: 15 new tests. workspace: 1599 passing.
- **W8-04 — Gamepad UI navigation + accessibility pass** (2026-08-21, closed): the pass its earlier HANDOFF deferred. `app.rs` now routes pad input through `GamepadNav`, and FRONTEND_UI.md §6's theme half exists as `crates/retroforge/src/accessibility.rs`. **The correctness trap was in the wiring, not the UI:** `PadBackend::poll` **drains**, so the obvious implementation — leave `PadRouter::poll` alone and add a second `backend.poll()` for the UI — hands each consumer roughly *half* the events, producing a d-pad that moves the menu on some presses and the game on others. Events are taken **once** and fanned out to `PadRouter::apply` and `GamepadNav`; `apply` was already public, so `rf-input` needed no change. Auto-repeat ticks on **wall-clock** rather than per-frame (repeat measured in frames speeds up on a 144 Hz display and crawls on a slow one), and nav actions enter egui's `RawInput` rather than a bespoke focus model — egui's focus is what AccessKit reports, so a gamepad driving it is visible to a screen reader *and* the headless harness. **A default `cargo build` does not type-check any of this**: the block is `#[cfg(feature = "gamepad")]`, which CI leaves off so the runner needs no evdev/udev, so the seven-item gate passes over it entirely. A green default build reported success while **skipping the change**, hiding a real error (`PadBackend` not in scope) — caught only by building with the feature, which is now recorded on the ticket as mandatory for anyone touching that block. **§6's contrast is measured, not asserted:** `accessibility.rs` implements WCAG 2.1's actual formula including the sRGB gamma expansion that is commonly skipped — skipping it *inflates* every ratio, i.e. flatters the palette, which is the wrong direction to be wrong in. Three of its nine tests exist to stop the module being decoration: the published anchors (21:1 black-on-white, 1:1 self), a **known third-party value** (`#767676` on white ≈ 4.54:1) so the transcription is checked against something other than its own extremes, and an anti-vacuity test that high contrast is **measurably better** than the default — without which shipping the same palette twice would pass everything. High contrast is **off by default**, since an accommodation imposed on everyone is the same mistake as a default-on enhancement (law 6); and `ui_scale` handles NaN explicitly because **NaN survives `clamp`**, and a NaN `pixels_per_point` renders nothing, leaving no way to open settings and undo it. workspace: 1608 passing.
- **RF-L-10 fixed** (2026-08-21, in W8-04): the flaky test diagnosed earlier in the session is now repaired, and `crates/retroforge/tests/**` turned out to be **inside** W8-04's `crates/retroforge/**` scope after all. `mode_invariant_corpus.rs`'s evidence directory takes a `std::process::id()` suffix. **It surfaced a fourth time while W8-04 was in flight — and this time with both processes still visible in `pgrep` (13 cargo processes), which is what made it demonstrable rather than merely suspected**: my gate came back green at 1608 passing while the stop hook's concurrent run went red, both sharing `CARGO_TARGET_TMPDIR` while the test `remove_dir_all`'d a fixed path in it. **The fix is proven against the real failure mode rather than reasoned about:** two deliberately concurrent runs of that suite both pass 6/6, where the same pairing previously produced the empty `replay-slice.rfreplay`. Cost across the session: four red runs, including the two stop-hook failures that could not be reproduced afterwards because the second process was gone by the time anyone looked.
- **W7-06 — SNES PPU hires, second pass** (2026-08-21, **criterion 2 delivered; criterion 3 still blocked, on a different and much smaller thing**): criteria 2 and 3 had been blocked with primary-source evidence that this core "composes ONE screen ... the missing half is not recoverable". **W7-16 has since closed and shipped exactly the missing mechanism** — `CoreSink::sub_scanline` — so that reason stopped being true, and `Ppu::render_scanline_hires` now composes the full 512 dots for modes 5/6 and for pseudo-hires in every mode. **Two things kept criterion 2 inside this write_scope.** First, **the width tag is the slice length**: `video_scanline` already takes `&[PpuPixel]`, so a 512-long line *is* a 512-wide line and `rf-core-api` needed no change — adding a separate width field would have created a second source of truth able to disagree with the data beside it, which is the pattern that bit this project three times in one day (`shape.rs`, `plugin.wit`, `example-mode7`). Second, **which screen owns which half-dot**: fullsnes defines pseudo-hires as `SHIFT SUBSCREEN HALF DOT TO THE LEFT`, so the sub screen takes the even/left dot and the main screen the odd/right, and true hires agrees; swapping them shifts the picture half a dot, which makes a hires ROM look subtly **soft** rather than obviously wrong — an eyeball passes that, a screenshot comparison catches it, exactly like the off-by-one row this file already documents. Hires is decided from the **latched** registers, so a mid-frame `BGMODE`/`SETINI` write changes the line it was written on rather than retroactively rewriting earlier ones. Six new tests, two of them anti-vacuity: the fixture puts BG1 on the main screen and BG2 on the sub so the halves differ in *layer* as well as index, because a fixture where both screens match cannot distinguish interleaving from duplication. **Criterion 3 is blocked on verification, not rendering, and the six waiver reasons in `tests/peterlemon_golden.rs` were rewritten because the old ones had become false** — leaving them would be the `example-mode7` rot over again. This module pins a golden only after a frame was "rendered to a PNG and LOOKED AT", a standard that **changed three of four outcomes** when W7-05 applied it, so it is load-bearing rather than ceremonial; PeterLemon ships a reference `.png` beside every ROM but `fetch-peterlemon-ppu.sh` takes only the `.sfc` files, and comparing one programmatically needs a PNG decoder this workspace does not carry. Pinning the hash of our own unverified output would assert correctness nobody checked — the same error the old waiver warned about, one step further along. rf-snes ppu: 46 passing. workspace: 1614 passing.
- **W7-06 golden-suite repair, and a regression I shipped** (2026-08-21): the hires commit `4ca5f93` made modes 5/6 emit 512-wide scanlines — correct — and **broke `tests/peterlemon_golden.rs`, which hard-asserted every line was exactly 256**. `MosaicMode5.sfc` is a mode-5 ROM, and the suite deliberately still *runs* excluded ROMs (so an exclusion cannot outlive its reason silently), so it hit `left: 512, right: 256`. **I did not catch this before pushing.** The W7-06 close reported eight green gate items, every one of them true, and every one structurally blind to this: the PeterLemon goldens are `#[ignore]`'d and `cargo test --workspace` never runs them — the hidden-gate trap this project already keeps a note about. Running the ignored suite one ticket later is what found it. The harness is now width-aware (a line is 256 dots, or 512 in hires — the invariant the slice-length-as-width-tag design implies), and the PPM dump header is written from the real width so a hires dump is no longer a file whose header and payload disagree. `MosaicMode5`'s exclusion reason was rewritten too: it claimed "this PPU has no hi-res path at all", which stopped being true at `4ca5f93`; it stays excluded for the reason that outlived the fix — nobody has looked at the 512-dot frame. Verified: `--ignored` golden run, 3 passed, RotZoom unchanged at `6ebfb8ce`.
- **W7-15 criterion 1 — attempted, reverted, and scoped** (2026-08-21): per-dot composition was built as **segmentation at write boundaries** (register state only changes where a write happens, so a line split at those boundaries composes identically to a dot-by-dot composer, without rewriting the BG/OBJ/mode7 fetchers and risking the 17 goldens criterion 3 protects). The plumbing was a single call site, since `bus.rs` already holds `timing`. **It was reverted because RotZoom's pinned golden changes under per-dot** — and that was *isolated* rather than guessed: disabling segmentation alone, with every other edit still in place, returned RotZoom to `6ebfb8ce` exactly, ruling out the more suspicious-looking `forced_blank` latch. HDMA is not the trigger (it runs before `latch_line`, which clears the buffer), composition was verified idempotent, so RotZoom's segmenting writes are **CPU writes during visible time** — exactly what per-dot says should take effect mid-line. The new frame is therefore plausibly *more* correct than the pinned one; but criterion 3 requires RotZoom unchanged, and this suite pins a golden only after a frame has been **looked at**, so shipping it would assert correctness nobody has checked on the most accuracy-critical path in the emulator. **The remaining work is now one verification step, not a build**: re-apply the design, look at the frame (`RF_GOLDEN_DUMP=1` emits a correctly-headed PPM), and if it is right, re-pin RotZoom and **amend criterion 3** — "RotZoom unchanged" is unsatisfiable for any ROM that writes registers mid-line, which is the exact class per-dot exists to render correctly.
- **W7-08 — the SPC700 cycle table, and gilyon cputest now passes** (2026-08-21, root blocker fixed; **ticket stays blocked on criteria 1 and 3**): the previous note predicted the fix exactly — "THE ROOT FIX IS A PER-OPCODE CYCLE TABLE FOR THE SPC700, which has none at all". It now has one. `Apu::step` had been charging a flat **2 cycles per instruction**, with a comment calling cycle counts "the cycle-accurate executor's business", and `SnesBus::catch_up_apu` computed a **cycle** budget then spent it as **instructions** — so the APU ran 2–5× fast and clobbered port echoes before the 65816 could read them. **The result that matters: gilyon cputest passes**, `test_num=0x0649/0x0649` with the ROM writing its own "Success" after 6.7M instructions — the ROM whose handshake that note traced to this bug, and one that decides its own verdict rather than being judged by an assertion we wrote. **The table is derived from the vectors, not transcribed.** Each SingleStepTests case carries a per-cycle bus-event array, so `cycles.len()` *is* that execution's cost; across 256 opcodes × 1000 cases, 228 are fixed, 28 vary, and the variance is **always exactly +2** — those 28 being precisely the `Bcc`, `BBS`/`BBC`, `CBNE` and `DBNZ` forms. Writing 256 numbers from memory is how a plausible-but-subtly-wrong emulator gets made, so `spc700_cycle_table_matches_the_vectors` **re-derives the table from the same data** and fails if a single entry drifts — table and oracle cannot disagree silently — while also pinning the two facts the table's *shape* rests on. Branch outcomes are read from the single `ops::branch` helper every conditional branch routes through, rather than reconstructed from a PC delta that would need per-instruction lengths. Two details carried from earlier findings: a **halted core still costs one cycle**, because charging zero is what froze the clock in W7-15's investigation (WAI waits for an interrupt that only arrives when cycles are spent), and overspend carries into the next catch-up so the APU cannot drift ahead one rounding error at a time. **Still open:** criterion 1 (the whole DSP — gaussian interpolation, ADSR/GAIN, echo with its ARAM buffer and FIR, pitch modulation, noise) is untouched; criterion 2 is half met (timing suites pass; BRR sample-exactness unverified); criterion 3 needs a **designated** SPC reference set that does not exist or is not fetched — check it is obtainable and licence-clear *before* claiming, or this stalls the way W7-05/W7-08/W7-11 already did on absent artifacts. workspace: 1614 passing; goldens unchanged.
- **Correction to the W7-08 entry above, and the fourth stale doc of the day** (2026-08-21): that entry says criterion 1 "(the whole DSP — gaussian interpolation, ADSR/GAIN, echo with its ARAM buffer and FIR, pitch modulation, noise) is untouched". **That is false.** All five are implemented and wired into `Dsp::mix` — the gaussian kernel with a unity-gain test, ADSR/GAIN envelopes, echo with its ARAM ring buffer, 8-tap FIR, feedback and FLG bit-5 write-disable, pitch modulation *including* the voice-0 exception `PMON` bit 0 requires, and the noise LFSR — and `crates/rf-snes/src/tests/dsp.rs` carries 14 tests over them. **I asserted the absence without reading the code**, taking `dsp.rs`'s module doc at its word; that doc still described W6-04b's skeleton scope and has now been corrected. This is the **fourth** stale second-source-of-truth found in one session (`shape.rs` beside the serde structs, `plugin.wit` read by nothing, `example-mode7` declaring an unconfigured decoder, now this) — and the first where the stale doc **propagated into the plan**: W7-08's own notes repeated the absence as fact and scoped its remaining work around it, and this entry then repeated it a third time. The pattern is worth naming precisely: a comment that describes scope is a claim about code, it rots exactly like any other duplicate of the truth, and nothing compiles it. **Where W7-08 really stands:** criterion 1 appears met (implemented and unit-tested, though never checked against hardware); criterion 2 is half met — the SPC timing suites now pass, BRR sample-exactness (FR-CORE-036) does not; criterion 3, an audio RMS comparison against a **designated** SPC reference set, is the one that would settle both and no such set is designated or fetched. **Implemented and tested is not verified against the machine**, and that distinction is the entire remaining content of the ticket.
- **W7-15 per-dot: investigated, and it reverses two of my earlier claims** (2026-08-21): I previously wrote that the per-dot RotZoom frame is "plausibly more correct than the pinned one" and that criterion 3 is "unsatisfiable as written". **Both look wrong.** Re-applying the segmentation on a scratch branch and diffing every golden: **31 of 32 ROMs are byte-identical**, and RotZoom differs by **105 of 57,344 pixels (0.2%) — all on row 0 alone**, one span from x=26 to the right edge. A change confined to the *first visible line* is not what a genuine mid-line effect looks like; it is what **frame-setup writes landing on line 0** looks like. Tracing every write the implementation treated as mid-line settles it: `$2104` OAMDATA (16,307 writes), `$2122` CGDATA (19,455 at a single dot), `$210D` BG1HOFS (9,839), and `$211C`/`$211D` — **RotZoom's own Mode 7 matrix** — at dots 1, 2 and 3. Bulk data-port transfers to OAM and CGRAM are what a game does during **vblank or forced blank**, and writes clustered at dots 1–3 are line/frame *setup*. **The defect is that `timing.dot()` cannot distinguish "dot N of the visible line being composed" from "somewhere in vblank"**, so setup writes are recorded as mid-line and split line 0. The pinned golden `6ebfb8ce` is **right**; the per-dot frame is wrong; **do not re-pin RotZoom**. The segmentation *design* is sound — 31 unchanged ROMs prove it inert when it should be — so the remaining work is **write attribution**: tag each write with **(line, dot)** and exclude vblank/forced-blank, then re-measure. And **criterion 3 is probably satisfiable as written** after that fix, contrary to what I claimed: if RotZoom's only change came from the attribution bug, correct attribution should leave it unchanged. No human needs to look at a frame for this ticket.

- 2026-08-21 — **W7-06 criterion 3: verification block became a defect.** A human looked at the six mode-5 Interlace frames and they render mangled. Splitting a 512-dot frame into its two half-dot planes shows 55,842/57,344 pairs identical (97.4%) with each plane individually sharp: the hires path duplicates the 256 picture instead of composing a 512-wide one. Instrumented, not guessed — every Interlace ROM reports `bg_mode=5 pseudo_hires=false`, so `render_scanline_hires` needs a double-rate BG fetch for modes 5/6 while keeping the current composition for pseudo-hires. `SETINI` bit 3 verified correct. **Goldens NOT pinned; W7-06 stays blocked and W7-10 stays blocked.** Also logged: swapping the half-dot order left the full gate *and* the `#[ignore]`d golden suite green, because every mode 5/6 ROM is waived — the hires path has no coverage at all.
- 2026-08-21 — **W7-06 CLOSED (third pass): true hires fixed, seven goldens pinned, W7-10 unblocked.** Two defects, neither the half-dot order. (1) Modes 5/6 need a *double-rate BG fetch* — one 512-wide picture split across the screens — not two independent 256-wide renders interleaved (that is pseudo-hires); `bg::HiresPhase` now separates the routes. (2) A hires tile is **sixteen** half-dots wide (`$2105` selects 16×8/16×16), so treating it as eight wrapped a 32-wide tilemap and rendered every line twice side by side. Mosaic also had to snap in the fetch's own space or each block fills with a two-colour stripe. All six Interlace ROMs plus MosaicMode5 pinned after being rendered and looked at; three mutation-checked unit tests added. Nine-command gate green, **workspace: 1617 passing**. Closes the hidden gate logged earlier the same day — the swap that used to go undetected now fails the golden suite. Criterion 1's "renderer letterboxing" clause remains outside this write_scope and needs an rf-renderer ticket or a scope amendment (Brad's call).
- 2026-08-21 — **W9-06 CLOSED: a real community HD pack imports end to end, and found four things our fixtures could not.** Brad ruled the fetch-only posture (`no-license-grant-fetch-only`, already carried by 81 manifest artifacts) applies, after research established that **no licence-clear HD pack exists** — every pack in the wild is derived from copyrighted game art and all three candidates report NO LICENSE. Artifact: AxlRocks/Megaman-Super @ `be6f9c2`, 7,349 tile rules. What it exposed: (1) a **real defect** — `<tile>` carries nine fields, not the seven the spec documents, and `parse_hires` required equality, rejecting the entire real-world corpus; Mesen's own loader takes a minimum, verified from source. (2) An **honesty violation criterion 2 forbids** — `<background>` (702), `<bgm>` (17) and `<patch>` (2) were dropped silently; they are now counted and reported. (3) A duplicate `<condition>` declaration. (4) 63 commented-out rules. Manifest: `subpath` → `subpaths: Vec<String>`, because fetching only the repo root would have manufactured 20 `MissingImage` reports for a gap our own fetch created. Criterion 3's proof is `#[ignore]`'d (network) and **not covered by the nine-command gate** — same hole as the hires path earlier today. Gate green, **workspace: 1617 passing**.
- 2026-08-21 — **W7-08 criterion 3 designated (Brad's ruling); ticket STILL BLOCKED on a sharper, confirmed defect.** The criterion asked for audio RMS against a reference that does not exist and cannot be sourced — no canonical hardware rendering of any SPC set is published, and generating one from another emulator proves agreement with that emulator, not correctness. Amended to blargg's recovered SPC test ROMs, whose verdict is their own. **This closes a "[thin]" flag `tests/rom-manifest.toml` has carried since W0**: the path it never located is `blargg-spc-6/` in `gitlab.com/higan/snes-test-roms` @ `26e8aa91`, the same repo that already supplies gilyon. All four ROMs pinned by sha256, fetched, hash-verified. **The finding:** `spc_dsp6.sfc` prints `Running tests:` → `Echo/basics` and never advances — byte-identical screen at 20M/40M/60M instructions while frames climb. Cause confirmed in code: `Apu::write_register` has **no `0xF3` arm at all** and its read arm is a literal `0xF3 => 0`, so the S-DSP is unreachable from the SPC700 and *no game can produce sound*. W7-09 found this statically; an outside ROM has now confirmed it independently and named the test that dies. All four ROMs stall on their own first test, and **one cause has not been shown to explain all four** — `spc_smp` stalls inside a CPU-instruction test. Unblocking needs a 128-byte S-DSP register file plus `$F2`/`$F3` plumbing; `Dsp` has no register-map layer today, so that is real work and was not half-done here. `crates/rf-snes/tests/blargg_spc.rs` is the acceptance test, deliberately **known-red**.
- 2026-08-21 — **CI ruling: GitHub is storage, not a gate.** Item F is resolved, and not the way it was framed: `docs.yml` had never executed, and neither had anything else. Every workflow run since roughly 2026-08-07 was rejected before starting with *"The job was not started because an Actions budget is preventing further use"* — 166 failures to 34 successes, both workflows, every commit, **not one a code failure**. Brad ruled to stop chasing it; recorded in `CLAUDE.md` under Build so a future session does not rediscover red CI and panic. **Recovered:** `scripts/docs-gate.sh` mirrors `docs.yml` (doc samples, plugin-SDK examples, profile validation, `mdbook build`). `mdbook build` had run nowhere, ever — it passes, so no latent breakage, and `docs/site/book/` is now gitignored (it was not, and a `git add -A` would have committed the built site). **Now unverified anywhere, stated as the honest cost:** Linux, the software-rasterizer GPU golden-frame path (`LIBGL_ALWAYS_SOFTWARE=1` vs Metal), and the cc65 deterministic fixture rebuild. Whether `scripts/local-gate.sh` covers `ci.yml`'s other steps (debugger pay-for-use, 5k-frame MVP boundary, un-profiled scroller replay, UI smoke + NFR-004, mode-invariant evidence) is **not verified** — that audit is a live follow-up.
- 2026-08-21 — **W7-08: the S-DSP is now reachable and clocked — and blargg's ROMs still fail, which is the point.** Shipped a 128-byte DSP register file with the full `$00`-`$7F` map, the `$F2`/`$F3` plumbing (there was **no `0xF3` write arm at all**, and the read arm was a literal `0`), and a 32-cycle sample clock driving `Dsp::mix` from `Apu::step_counted` — because being *programmable* is not the same as *running*: `mix()` was called from nothing but tests. Both halves mutation-checked; the clock test was rewritten after its first version survived deleting the `tick_dsp` call, since it exercised the function directly and never asked whether anything invoked it — the same shape as the defect. Key-on resolves the sample address through `$5D` DIR **at key-on**, not at SRCN-write time. 10 new tests, **workspace: 1627 passing**, gate + docs-gate green. **The remaining blocker is the IPL boot HLE, now traced:** the 65816 spins in a port-wait at `$00:815C` while the SPC700 NOP-slides through all-zero ARAM at `$C11F` — `IplBoot::cpu_wrote` took its "just run" branch and jumped where nothing was uploaded. Next step is to **log blargg's actual `$2140`-`$2143` write sequence before touching `cpu_wrote`**.
- 2026-08-21 — **W7-08: IPL boot handshake fixed — and it was never the DSP.** The HLE was *edge-triggered on the CPU's store*. blargg's uploader begins a transfer with a 16-bit `STA $2140`, which lands as two byte writes with **port 0 first** (traced with a port logger: `idx=0 val=CC` while port 1 still held `$00`, then `idx=1 val=01`). So the handshake read the "kind" byte one instruction early, saw `0`, took the "just run" branch, and jumped to `$0400` where nothing was uploaded — the SPC700 NOP-slid through empty ARAM while the 65816 spun at `$00:815C` forever. `IplBoot::poll` is now **level-triggered on the APU's clock**, which is what the real IPL is: a polling program that cannot see a half-finished write, and is naturally idempotent because each accepted value advances what it waits for. It must be called from **both** `step_counted` *and* the boot branch of `catch_up_apu` — that branch deliberately skips `step_counted`, so polling in one place left the handshake frozen; caught by re-running the trace, not by assuming. Upload now completes, the SPC runs blargg's code, 9,009 port events in 8M instructions. gilyon and the PeterLemon goldens re-verified. 2 mutation-checked tests, **workspace: 1629 passing**, gate + docs-gate green. **Cause 3 remains open and uncharacterised:** all four ROMs still print only their first test name at 200M instructions. That rules out a dead SPC, a failed upload and a stalled handshake — it does not say why the first test never finishes.
- 2026-08-21 — **W7-08 cause 3 identified: blargg's SPC ROMs need the real Nintendo IPL, which this project will never contain.** With the DSP wiring and the boot handshake both fixed, the SPC700 sat at exactly one PC — `$0495`, all four ROMs, all 10,000,000 sampled instructions. The code there is `MOV A,!$FFC0 / CMP A,#$CD / BNE * / JMP !$FFC0`: it reads IPL byte 0 **as data**, spins unless it is `$CD`, then **executes** the IPL. It reads `$EF` because `IPL_STUB` is ours (law 5; Brad's 2026-08-20 ruling extended it to "not in a fetch list either"). **`apu/mod.rs`'s own doc predicted this and got the population wrong** — it said "no commercial title is known to do that", which is still true and was never the whole population: test ROMs do it, and test ROMs are what verify this emulator. Corrected in place (RF-L-11). Shipped `Apu::set_ipl_rom`, the "user supplies it" door the ruling explicitly left open — **no bytes added, nothing shipped or fetched**; `RF_SPC_IPL_ROM` points at a dump of your own console's IPL, and without one the suite **skips** rather than fails. 3 new tests, **workspace: 1631 passing**, gate + docs-gate green. **W7-08 stays blocked for an honest reason:** criterion 3 cannot be *verified* here, because verifying it requires a ROM we will never hold. A clean-room IPL is a live option and is **Brad's call**, not one to take unilaterally — a faithful 64-byte reimplementation plausibly converges on identical bytes, which is exactly the line law 5 draws.
- 2026-08-21 — **W7-10 CLOSED: PAL timing selectable, and criterion 2's premise was wrong.** `timing::Region` (Ntsc/Pal) on `Timing`, selected via `SnesSystem::set_region`. Figures verified against fullsnes ("V counter 0 to 261 in NTSC mode", "0 to 311 in PAL mode") and the Super Famicom Development Wiki (PAL master clock 21.281370 MHz = 4.8× chroma, vs NTSC 21.477270 MHz); a scanline is **1364 master cycles in both**. **Criterion 2 said "master clock, lines per frame and vblank start switch together" — vblank start does NOT switch.** PAL renders the same 224 visible lines (239 overscan); all 50 extra scanlines are vblank (37 vs 87). The tempting bug — "more lines means more picture" — would letterbox every PAL game differently from hardware, and is now tested explicitly. Also removed a second source of truth: `speed.rs`'s `MASTER_CLOCK_HZ` derives from `Region::Ntsc`, and frame rate is computed rather than written down. **Criterion 3 is two tests because one would be vacuous:** a no-artifact frame-ratio test (312/262) and a fetch-gated golden comparing four PeterLemon ROMs at the same frame; both mutation-checked against an inert `set_region`. **Two of my own errors the tests caught:** the frame ratio written upside-down, and — the real trap — comparing the regions after the same *instruction count*, which leaves them at different frame counts and made `8x8BGMap8BPP32x32` look like a region leak when the ROM simply scrolls in its main loop. The test now compares only when the ROM-controlled PPU inputs match, and asserts at least 2 ROMs were actually compared. **`crates/retroforge/**` deliberately untouched:** the app never constructs a SNES core, so a region toggle would be wired to nothing; `FramePacer` also hardcodes the NTSC period and takes no parameter. Both are follow-ups for whoever wires the SNES core into the app. **Workspace: 1638 passing**, gate + docs-gate green.
- 2026-08-21 — **W7-15 CLOSED: per-dot SNES PPU composition, and the earlier prediction held.** With correct write attribution **RotZoom is unchanged** and criterion 3 needed no amending — all 32 PeterLemon goldens, both undisbeliever goldens, gilyon and the region goldens are green. Shipped `Timing::mid_line_position` (a write is mid-line only when the beam is on a *visible* line inside the drawn dots — line 0 is vblank, hblank belongs to the next line), per-line write recording, and `compose_line_segmented`, which splits a line at its write dots. Segmentation rather than a per-dot fetcher, so the BG/OBJ/Mode-7 fetchers are untouched and a line with no writes composes exactly as before. **Two things the first attempt didn't know, both found by measuring:** (1) **HDMA writes are not mid-line** — `hdma_run_line` is driven from the frame loop at whatever dot the CPU reached, so every HDMA write was splitting the line it was meant to *set up*; StarWars turned its starfield into a grid of dashes. (2) **Data ports must never be replayed** — OAM/VRAM/CGRAM writes have already landed and auto-increment their address registers, so replaying one corrupts the rest of the line. **A design correction mid-implementation:** widening `LineState` to make rewind work fixed the split *and broke StarWars*, because `LineState` is latched for every line — a real semantic change, and exactly the "fixes one suite, silently breaks another" failure criterion 3 exists to prevent. Replaced with `PpuRegs`, snapshotted only for lines that actually receive a mid-line write. **Criterion 2, honestly:** the two glitch ROMs hold stable goldens but **still hash identically to each other** — their glitch is HDMA-driven `$2100`, which this model treats as line setup; making them discriminate needs HDMA scheduled at its true H-position, which is beyond segmentation. `hdmaen_latch_test` stays excluded for index-domain vacuity (pre-existing, unit-test covered). 7 new tests, every one mutation-checked. **Workspace: 1643 passing**, gate + docs-gate green.
- 2026-08-21 — **W7-13: both blockers cleared, but measuring the set first changed what criterion 2 can mean. Not claimed — needs a ruling.** W7-15 and W7-16 are done, so nothing external blocks it. Surveying all 29 fetched undisbeliever ROMs (new `survey_the_whole_set` tool — prints, asserts nothing) found **two distinct pixel hashes across 29 ROMs**: 13 render one identical 7-index frame and 16 render an entirely blank 1-index frame. Different tests, same picture — the RedSpace index-domain vacuity at scale, because what these ROMs test (INIDISP brightness, forced-blank timing, DMA bugs) is exactly what law 4 keeps out of the indexed pixel stream. Pinning 29 goldens would pin the same two pictures 29 times while reading as full coverage. **What W7-15 unexpectedly made observable:** mid-line write records give 7 distinct hashes, and the `inidisp_hammer` family separates cleanly (1,988 writes/70 lines vs 5,460/224 vs a single write) — a signal that did not exist before per-dot. So ~8 ROMs can get a discriminating golden; the other 21 have no mid-line writes and stay indistinguishable. **The decision I did not take:** hashing the write record pins *our instrumentation* rather than rendered output — a sharp regression detector for exactly these ROMs, but coupled to `Ppu::is_segmentable`. Options recorded on the ticket. Also noted: the three HiColor exclusions still claim "needs the sub-screen this core does not have", which W7-16 made untrue — the exclusion likely still stands, but on the index-domain argument, and should be re-worded against the real reason.
- 2026-08-22 — **Ruling (Brad): the GitHub Actions budget is not being increased.** This makes the 2026-08-21 "GitHub is storage" position permanent rather than a dip to wait out, and it is recorded that way in `CLAUDE.md`. **It also exposed a now-false claim:** W5-05's notes asserted the 3-OS build matrix "already exists and is green in CI". It is not green and cannot be — hosted Actions has rejected every run since ~2026-08-07. The matrix still exists and is presumably still correct; what is gone is any evidence that it passes. **Nothing in this repo may cite "green in CI" as proof from here on.** W5-05 criterion 1 is now unreachable for two independent reasons (the 2026-08-19 private-repo ruling, and no hosted CI), and cross-building Windows/Linux from the darwin dev machine is not a workaround worth pretending to — wgpu makes it awkward, and an artifact nobody has run on the target OS is not evidence of a release. Options recorded but deliberately not set up: a self-hosted runner (GitHub does not bill self-hosted minutes on private repos; the March 2026 platform fee was postponed indefinitely), Gitea Actions on the `origin` remote, or amending criterion 1 to platforms that can actually be built and run. W5-05's criteria 2–4 need no CI at all and remain real work. **Swept the repo for other CI-as-evidence claims and it came back clean** — the remaining hits in `docs/TESTING.md` and `plan.json` are historical narrative about past incidents (true statements), and every CI-citing *exit criterion* in `docs/ROADMAP.md` belongs to a phase that is 100% complete (0, 3, 4), so each was met while CI still ran. The two phases with open work (5 and 7) cite no CI. No live criterion is blocked by this ruling.
- 2026-08-23 — **W7-13 criterion 1 fully green: the three HiColor ROMs promoted from EXCLUDED to pinned goldens.** They were excluded on a reason W7-16 made false — *"colour-math HIGH COLOUR, which needs the sub-screen this core does not have"* — and `CoreSink::sub_scanline` shipped. Re-checked the reason rather than deleting the entry, and they turned out to be perfectly pinnable: 155/240/155 distinct resolved colours, real pictures, nothing like the all-backdrop frames (1 colour, re-measured) that keep the RedSpace pair excluded. **30 pinned, 2 excluded, 32 of 32 fetched ROMs accounted for.** Looked at before pinning, and the caveat is the important half: the *shapes* are unmistakable (Dirk with legible "DIRK The DARING" lettering, a smooth blue→green gradient, the Myst island), but the *colours* in a PPM dump are wrong and cannot be otherwise — all three run mode 3 with `$2130` colour math enabled, and the dump resolves indices against one palette with no blending, so Myst's sky comes out bright yellow against the pale blue-white the same scene correctly shows in `InterlaceMystHDMA`. Law 4 working as designed. **These goldens pin the main-screen composition, not the blend** — if colour math regresses they stay green, and `a_colour_math_change_is_visible_on_the_sub_screen_channel` is what fails instead. Criterion 3 holds; **criterion 2 still needs the oracle ruling**, so W7-13 stays blocked. Gate + docs-gate green, **workspace: 1643 passing**, all four ignored suites green.
- 2026-08-23 — **The whole undisbeliever set is now accounted for: 2 pinned + 27 excluded = 29 of 29, all run every pass.** Before this, **26 fetched ROMs were in neither list** — never run by any test, never reported, dead weight in `roms/`. The gap was invisible because the suite only iterates its two lists; PeterLemon has always accounted for all 32 of its ROMs, this one accounted for 3 of 29. **Deliberately does not pre-empt the oracle ruling:** each exclusion carries its measurement, in three families — (a) 5 ROMs that hash *identically* to the two pinned ones, so pinning adds a third copy of one picture; (b) 13 that render an entirely blank frame (1 palette index), the RedSpace vacuity; (c) 8 marked *"excluded pending a ruling, not because it is vacuous"*, each naming its own distinct mid-line `$2100` profile (1,988 writes/70 lines, 5,460/224, 1,724/101, 1,844/108, and one with exactly one write). Family (c) is exactly the set that becomes pinnable if the write-record oracle is adopted, and each entry says not to pin it until the ruling lands. 3 of the 27 never leave forced blank; the loop reports that case distinctly. **Criterion 2 is still not met** — "the set is green" cannot honestly mean 2 pinned hashes — so W7-13 stays blocked. Gate + docs-gate green, **workspace: 1643 passing**.
- 2026-08-23 — **W7-13 CLOSED. Criterion 2 settled by adding a second golden dimension — a design call taken deliberately, documented as reversible, with its cost written into the code.** The problem: across all 29 undisbeliever ROMs there are only **two distinct pixel hashes**, because what they test (INIDISP brightness, forced-blank timing, DMA bugs) is exactly what law 4 keeps out of the indexed pixel stream. Pinning 29 picture hashes would have read as full coverage while proving nothing. **`WRITE_GOLDENS` pins the sha256 of each ROM's mid-line write record** — the `(line, dot, register, value)` sequence that landed during active display, a signal that exists only because W7-15 recorded writes per line. Six ROMs have six different records; two more are byte-identical to a pinned one in *both* dimensions and are excluded as exact duplicates rather than pinned as a third copy. Unlike pixel goldens these don't require the ROM to leave forced blank — `inidisp_hammer_8f0f` never does, and its record is still well defined, which is the point of measuring the *driving* rather than the *drawing*. **Final accounting: 2 pixel + 6 write + 21 excluded = 29 of 29, no overlap**, every excluded ROM still run and reported. **The cost is stated in the code:** these pin *our instrumentation*, coupled to `Ppu::is_segmentable` — deliberately, since a change there changes what these ROMs measure, so they *should* fail and be re-examined. Mutation-checked: adding `$2100` to the replay-exclusion list fails exactly those six. Reversible in one step. Criterion 1 closed earlier the same day (HiColor promotion); criterion 3 held throughout. Gate + docs-gate green, **workspace: 1643 passing across 104 suites**.
- 2026-08-23 — **W5-05 CLOSED. All four criteria, and criterion 4 is EXECUTED rather than described.** Brad released the hold with "wire into release step, and work to finish that". Shipped `scripts/release.sh`, `scripts/release-notes.mjs` and `docs/RELEASE_CHECKLIST.md`, and **actually ran the release at v0.1.0** — `docs/releases/v0.1.0/` holds the notes and drill log, `fixtures/releases/v0.1.0/` holds three archived fixtures. The script refuses a dirty tree (a release describes a *commit*) and deliberately does **not** tag or publish. **The drill runs BEFORE archiving**, which is the whole point of R-F3 — archive first and it "verifies" the fixtures it just wrote, green and proving nothing. *That actually happened during implementation:* the first run had already archived v0.1.0, so a re-run would have self-verified; that output was deleted and the release re-run clean, which is why the log honestly reads `0 prior fixtures`. **Both halves of the drill**, because R-F3 names `.rfstate`/`.rfreplay` and my first pass covered only the state half — archiving a replay and never checking it parses is exactly the ceremonial-requirement failure R-F3 exists to prevent. Both drills *walk* `fixtures/releases/` rather than naming files. **FR-STATE-005 moved somewhere stronger than it asked for:** it says "load in CI forever" and there is no CI; neither drill is `#[ignore]`'d, so `cargo test --workspace` runs both every pass and today verifies 2 archived states + 1 replay. Criterion 3 has one source of truth — the notes *read* the accuracy table from `docs/evidence/local-gate.json`, which `validate-evidence` already refuses if generated from a dirty tree. Criterion 1 as amended: host artifacts built, and the notes **name** the platforms that cannot be produced and why. **Workspace: 1645 passing**, ten-command gate + docs-gate green. **Board: 139/140.**
- 2026-08-23 — **W7-08's blocker solved without a boot ROM — and the SPC/DSP has an external oracle for the first time.** Brad ruled "if you can download one from online to test with that is good, and I accept the risks". Downloading Nintendo's copyrighted firmware was **declined** — that is the infringing act itself, not a risk to accept on someone's behalf — and clean-room assembly was authorised instead. **It turned out to be unnecessary**, which verifying the mechanism first is what revealed: probing showed `ipl_enabled=true` at the check (the window *is* banked in) and that **byte 0 = `$CD` alone gets past the spin loop**. The fix is one constant and one hook: `IPL_STUB[0] = $CD`, a compatibility constant programs read as data (and just the opcode for `MOV X,#imm`, which any boot ROM setting up a stack pointer begins with), plus `Apu::reenter_ipl`, which HLEs the jump-back the way a real boot ROM re-runs its handshake. **No Nintendo bytes, no download, and no 64 bytes of clean-room assembly whose faithful reimplementation would plausibly have converged on the original anyway** — the exact law-5 risk being accepted. It extends the 2026-08-20 HLE ruling rather than reversing it. **What the oracle reports:** `spc_dsp6` → *Echo/basics **Failed 03***; `spc_smp` → *Passed 01* with hashes for three more groups; `spc_timer` and `spc_mem_access_times` producing real timing tables. Those are accuracy results, not infrastructure failures. **W7-08 stays open, honestly:** criteria 2 and 3 want these *green*, and they report failures. Closing on "the ROMs execute" would be exactly the ceremonial-green this project keeps catching. Remaining work is DSP/timing accuracy — starting with the echo unit and envelope rates, which `dsp.rs`'s own doc admits are a proportional step rather than the hardware rate table. **Workspace: 1645 passing**, ten-command gate + docs-gate green.
- 2026-08-23 — **W7-08: three real DSP bugs fixed, each caught by the oracle and each verified against a source.** (1) **Echo buffer at EDL=0** was 16 bytes on a written-down assumption of "a 4-sample minimum"; it is **4 bytes — one stereo sample** (SNESdev: *"when EDL=0, the buffer is 4 bytes (1 sample) rather than 0"*). A unit test had the wrong number baked in with that assumption as its comment. (2) **The FIR filter** summed all eight taps then applied one `>>7` and one clamp. Hardware does `>>6` **per tap**, **wraps** at 16 bits after taps 0–6 while tap 7 **clamps**, then masks `& 0xFFFE` for the 15-bit left-aligned buffer — three separate differences. Tap *order* was already right. (3) **ENVX/OUTX are not read-only.** I had modelled them as computed-live with writes ignored *and written a test asserting it*, reasoning that returning a written value "would be a convincing lie". SNESdev: *"VxENVX is technically writable… The S-DSP updates this register once per sample."* Both halves matter — the write sticks, and the next sample lands on it. **The ROM caught it:** `spc_dsp6`'s first check writes `$88` to `$08` and reads it back; it read `00` and gave up. It now reads `88`, and the test progresses from 8 DSP reads to 24. **Why it still says `Failed 03`, now understood:** tracing every `$F2`/`$F3` access shows the failing check *counts how many reads survive before the DSP overwrites ENVX* — 4, then 1, then 1, then 0. It measures **where inside the 32-cycle sample** voice 0's ENVX is written; `mix()` updates all eight voices at once. **The remaining work is a cycle-accurate S-DSP** — architectural, not a bug fix, and exactly what this suite exists to test. Nothing regressed: 25 DSP tests, all 32 PeterLemon goldens, gilyon, undisbeliever, region suites green. **Workspace: 1645 passing.**
- 2026-08-23 — **W7-08 blocked on a documented per-cycle schedule (Brad's call, on my recommendation). Board: 139/140.** This is a *different and much better* block than the one it carried for weeks: it was "no oracle exists and the ROMs hang forever"; it is now "the oracle works, names a specific architectural gap, and closing that gap needs a spec we don't have". **Banked:** criterion 1 met; the S-DSP reachable and clocked; blargg's four ROMs running and reporting real verdicts with no boot ROM; three source-verified accuracy fixes. **Remaining:** criteria 2 and 3 need a **cycle-accurate S-DSP** — a 32-step state machine placing every register and memory access at its exact SPC cycle, which is precisely what this suite exists to test. **Why blocked rather than hard:** the complete 32-cycle schedule was not located (fragments exist — echo at cycles 22/29 and 23/30, FIR coefficients 22–25, EFB 26, PMON 27 — but no full table for eight voices). Without a spec, building it means guessing placements and using a pass/fail ROM as a search oracle, which can converge on something that passes without being right — this project caught three plausible-but-wrong models in one week. There is also a licensing question that is **Brad's, not mine**: the likely complete source is GPL emulator code, and reading it to reimplement is the IPL tainting question in a different family. **Unblocked by any of:** a doc with the full table (anomie's `apudsp.txt` — canonical host's cert has expired, needs a live mirror); a ruling on extracting timing *facts* from GPL source; hardware measurement; or amending criteria 2–3 to what a sample-granular DSP can honestly claim and filing cycle accuracy as its own ticket. **The last is probably right** — cycle accuracy is a phase of work, not a criterion buried in an 8-point ticket.

- **W10-01 — the HUD did not fit the window it ships in** (2026-08-25):
  Brad, looking at the running app: *"the hud and navigation … is very
  basic and not slick and the bottom bar overflows too much so you can't
  see it all"*. **Measured** with a throwaway `egui_kittest` harness
  reading AccessKit bounding boxes at the size `main.rs` actually opens:
  the bar needed **1539 px** in a **768 px** window, and **eight controls
  were laid out entirely off-screen** — Heuristics, Compare, Layers
  (debug), Controls…, Library…, Settings…, Debug Viewers, Camera — plus
  the status label, which was last in the row. **Library, Settings and
  Controls therefore had no reachable opener at all.** Not a cosmetic
  complaint: three windows were unopenable in a default install.

  **A FIFTH HIDDEN GATE, same family as the four closed this arc.**
  `tests/ui_smoke.rs` pins its harness to 1600x1000 — 2.08x the real
  window — behind a comment calling that size *"load-bearing, not
  cosmetic"*, **because smaller sizes clip**. The clipping had been
  noticed and worked around *in the test* instead of fixed in the app,
  and no test anywhere ran at the shipping size. 1645 tests were green
  the whole time. `tests/hud_fits.rs` now measures against
  `app::WINDOW_SIZE` — one constant `main.rs` also reads, so a test with
  its own copy of the number cannot drift — and includes a vacuity guard
  asserting the detector can still fail.

  **A SIXTH: `accessibility.rs` was orphaned.** It has defined an
  AAA-verified accent, a high-contrast palette and a bounded `ui_scale`
  since W8-04, and **nothing imported it** — its tests asserted the
  palette *arithmetic* was AAA-compliant, which passes forever whether or
  not egui ever draws with those colours. That is why every control
  rendered as the same grey rectangle: there was **zero** style
  customization in the crate, no `set_visuals` anywhere. It now drives
  `ctx.set_visuals`/`set_zoom_factor`, has a home in `settings.toml` and
  an Accessibility tab, and is `normalized()` on load — the module doc's
  own warning is that a settings file with `ui_scale = nan` bricks a
  window whose Settings you then cannot open to fix it.

  Shipped: bar thinned to FRONTEND_UI §3.2's four items (badge · FPS ·
  A/V dot · profile chip) plus transport, with the status text laid out
  **first from the right** rather than last; FPS and the A/V indicator
  built (neither existed — A/V fill rides on `FrameMsg` because the core
  thread owns `AudioOut`); the rest moved to View and Enhance menus; the
  permanently-disabled `Switch mode (W4-05)` placeholder removed (W4-05
  had *shipped* — a dead control advertising a closed ticket); and
  `ComboBox::from_label("Mode")` fixed, which rendered its label to the
  RIGHT and made the bar read "[Accuracy v] Mode" backwards.

  Gate: fmt, clippy `-D warnings`, **workspace 1649 passing / 31
  ignored**, validate-arch, validate-plan — all green locally.
  **UNVERIFIED: no after-screenshot.** The workstation locked before one
  could be taken, so the *subjective* half of Brad's complaint — "not
  slick" — has NOT been signed off by eye. The `before` is captured. Do
  not call the visual half done until someone looks at it.

  Deliberately NOT done, split to **W10-02**: Enhance and Author are
  still floating windows rather than dock tabs. That is the root cause —
  every workspace that did not get docked added a toggle to the HUD — but
  `egui_dock` is confined to `debug_dock.rs` by an explicit layer rule,
  so docking them is an architecture decision, not UI polish. Also still
  unbuilt from §3.2/§3.1: the status bar does not auto-hide, the profile
  chip does not click through to an inspector, and the Library is a
  window rather than the app's home screen.

  One pre-existing flake seen and NOT caused here:
  `core_thread::tests::injected_panic_on_core_thread_…` failed once under
  machine load on a 5 s `recv_timeout`. 5/5 green on both the unmodified
  and the modified tree when run alone; left as-is rather than papered
  over, but it is a real timing sensitivity in that test.

- **W10-01, second pass — the theme, and two defects it exposed**
  (2026-08-25, on Brad's ruling): Brad chose the accent-led palette over
  a hierarchy-only pass. `accessibility::Palette` grew from three colours
  to five — `background`, **`raised`**, `text`, `text_muted`, `accent` —
  because a single surface is *why* every control rendered flat: with
  nothing to sit **on**, a primary action, a disabled button and a
  non-clickable status badge are the same rectangle. Every one of the six
  text/surface pairs was computed **before** the values were written and
  clears **AAA in both palettes**; the accent moved from `#5AAFFF` to
  `#6FBAFF` for one measured reason — `#5AAFFF` is AAA on `background`
  but **6.84:1 on `raised`**, and a focus ring is drawn on controls,
  which sit on `raised`. The tests now assert over `Palette::pairs()`
  rather than a hand-copied list, so a colour added without an assertion
  is impossible, plus a vacuity guard that the two surfaces actually
  differ (identical surfaces would pass every contrast check and still
  be perfectly flat).

  **Two real defects surfaced, neither of them cosmetic.** (1) The
  Controls window is two players x every NES button with a Clear each —
  **1105 px of content in a 720 px window**. egui cannot honour a
  position for a window that does not fit, so it pinned the window to
  y=0, **on top of the menu bar**, and File/View/Enhance were unclickable
  while it was open. Since the View menu is now the only route to
  Library, Settings and Debug Viewers, that left the app navigationally
  dead — W10-01's original complaint wearing a different hat. Fixed with
  a `ScrollArea` (which is what actually bounds it) plus a `max_height`
  and a `PANEL_WINDOW_ORIGIN` below the menu bar. (2) The View menu did
  not close on toggle, so it sat under the "View" button and the next
  click on "View" landed on a menu row instead — it opened the Controls
  window while `ui_smoke` was trying to open the menu.

  Both were found by the UI tests, not by reading: `ui_smoke` went red on
  the theme change and stayed red through two wrong theories before the
  window rect was actually printed. `hud_fits.rs` now asserts no window
  starts above the menu bar's bottom edge, verified to fail on a bad
  `PANEL_WINDOW_ORIGIN`.

  Also: `◆` was rendering as a tofu box in the shipped window — it is not
  in egui's bundled font — swapped for `◇`/`○`, which are. Visible only
  in a screenshot, which is the argument for the screenshot being
  evidence rather than a formality.

  Gate: fmt, clippy `-D warnings`, **workspace 1651 passing / 31
  ignored**, validate-arch, validate-plan — green locally, with the app
  process stopped (the known `injected_panic_on_core_thread` 5 s
  `recv_timeout` fails under CPU load; it failed twice today, both times
  with a release build running alongside, and passes 5/5 otherwise).

- **W10-01 polish pass — `/frontend --polish`, and a third tofu box**
  (2026-08-25): five changes, the skill's cap. (1) A **type scale** where
  there had been exactly one size — §3.2's four readouts drop to `Small`
  so ambient telemetry stops competing with the transport buttons. (2)
  The two chrome strips get `raised`; the play area keeps `background`.
  **No hairline**, deliberately: a border wants a mid-tone between the
  two, every colour this app renders is one of five whose contrast is
  asserted, and inventing a sixth to save a step would break that rule
  for decoration on top of a boundary that already exists. (3) **Six
  separators down to two** — one dividing controls from telemetry, one
  before the status text; the rest is 12 px of grouping space. (4) A real
  **empty state**: it used to be `ui.label(&self.status)`, the *same
  sentence the status bar was already showing*, centred in 600 px of
  nothing. (5) One eased hover on the primary action, hand-animated via
  `animate_bool_responsive` because an immediate-mode button recomputes
  its fill every frame and hover is otherwise a step function.

  **THE FINDING: three tofu boxes, two of them shipped while fixing the
  first.** A missing glyph does not fail, warn or log — egui draws a tofu
  box and carries on, the accessibility tree reports the *correct* label,
  and every assertion in the repo stays green. `◆` shipped that way; its
  "fix" was `◇`, **also absent**; the healthy A/V dot was `●`, absent
  too, and no screenshot could have caught that one because it only
  renders with an audio device open. Probing `Fonts::has_glyph` gave the
  real answer: present are `·` `…` `—` `○` `■` `★` `☆` `›`; absent are
  `◆` `◇` `●` `▸` `▪` `▫` `□`. **The bundled monospace face has none of
  them at all** — and the frame/scanline readout rendered `f12 · sl34` in
  monospace, a tofu box between every frame number.
  `crates/retroforge/tests/glyphs_render.rs` now asks the font instead of
  guessing, per family, with a vacuity guard (`MONOSPACE_GLYPHS` is
  empty, so one of the two tests would otherwise pass on nothing).

  Gate: fmt, clippy `-D warnings`, **workspace 1654 passing / 31
  ignored**, validate-arch — green, app rebuilt and confirmed running.
  Deferred to ux-engineer, not fixed here (out of this agent's domain):
  the A/V indicator distinguishes its three severities by **colour
  alone**, which is a WCAG 1.4.1 gap; the glyph and hover text carry
  known-vs-unknown but not healthy-vs-starved.

- **W10-01 CLOSED** (2026-08-25). Final fix: the A/V indicator's three
  severities were separated by **colour alone** — WCAG 1.4.1, and it
  fails for a red/green deficiency, a washed-out projector, or a
  greyscale screenshot. Now `a/v low` / `a/v ok` / `a/v high`, with the
  colour repeating the message rather than carrying it. **Words, not
  three shapes, for a concrete reason:** the bundled font's verified set
  is `○ ■ ★ ☆`, the stars are spoken for by the profile chip, and
  reaching outside that set is exactly how three tofu boxes shipped.
  `○` and `■` then came straight back out of `PROPORTIONAL_GLYPHS` — a
  vocabulary listing glyphs nothing draws is a claim nobody checks.

  Gate: fmt, clippy `-D warnings`, **workspace 1654 passing / 31
  ignored**, validate-arch, validate-plan. Before/after screenshots at
  768x720 are the evidence for the subjective half.

  **W10-03 filed**: the Library becomes the home screen (§3.1/§2's IA),
  which is the last large gap between this shell and the spec — the app
  still boots to an empty play area, and the library is a checkbox-
  toggled floating window. W10-01's empty state is the right FALLBACK
  for an empty library, not the right home. Most of the work exists
  (`crate::library`, `library_roots`, and the three first-run states
  G-21 already forced apart) and should be moved, not rewritten.

- **W10-03 — the Library is the home screen** (2026-08-25): §2's IA puts
  Library at the root (*Library (home) → Play view → Workspaces*); what
  shipped booted to an empty play area with the library behind a
  checkbox. Now: no ROM open ⇒ the window **is** the library — search,
  All/NES/SNES filters, count, Rescan, Add folder…, and a full-width
  zebra list. `File ▸ Close ROM` is the way back, and the return costs no
  rescan (asserted by counting folder walks across the round trip, since
  a rescan of an unchanged folder is otherwise invisible from outside).
  The scanning, hash identity and G-21's three first-run states were all
  already here and are unchanged — this moved **where they live**. The
  floating Library window and its View-menu toggle are gone: two routes
  to one surface is the duplication this ticket exists to remove.

  **A CORRECTION to what W10-01 committed.** That commit claimed egui
  "publishes AccessKit nodes for the bar's buttons and **not** for its
  plain labels", said it was *verified by dumping every node in the
  panel*, and built a second instrument around it. **It is wrong.** A
  `Label` puts its text in AccessKit's **`value`** field and leaves
  `label` empty; the dump only read `label`. Labels were in the tree the
  whole time. `hud_fits.rs`, `ui_smoke.rs` and the new tests now read
  both — which means `hud_fits`'s clip detector had been measuring
  buttons and nothing else, reporting an empty list, *which looks exactly
  like success*. The layout instrument is still needed, for the real
  reason (a right-to-left group does not clip, it slides off the left
  edge), but not for the reason first given.

  **A NEW CAPABILITY, and the honest reason for it.** Three defects this
  arc were visible in a screenshot and NOWHERE else — `◆`, its equally
  absent "fix" `◇`, and `●`, which no screenshot could have caught since
  it only renders with an audio device open. Every test in this repo
  examined the widget *tree*; nothing examined what was *drawn*.
  `crates/retroforge/tests/renders.rs` now renders the real window
  off-screen via `egui_kittest`'s `wgpu` feature and asserts the frame is
  not degenerate (a blank window is one flat colour — and every other
  test passes on one, because the tree is built either way). Frames are
  written to `target/ui-renders/` for a human to look at.
  **Deliberately no golden images**: a reference PNG for a UI under
  active design goes stale on every legitimate change, and a golden
  nobody trusts gets forced back into place until it asserts nothing.

  This also removed the session's dependency on the workstation being
  unlocked — three capture attempts today returned a black screen or the
  lock screen.

- **The `injected_panic_on_core_thread` flake, diagnosed and fixed**
  (2026-08-25): it failed three times today and passed 5/5 whenever run
  alone, so it was written off twice as load sensitivity. It is a real
  defect in the test. The path it waits on has one expensive step —
  `Backtrace::force_capture()` inside the panic hook, i.e. full
  symbolization, which a debug build does not do quickly — and the bound
  was **5 seconds** against a run that takes ~0.7 s unloaded. That is a
  standing claim that the developer's machine will never be more than
  ~7x busy. Measured after the fix: **6.75 s solo** on a machine merely
  warm from this session, i.e. it would now fail with nothing else
  running at all. The bound is a LIVENESS assertion — the ticket demands
  that a contained panic reports rather than vanishing, and without
  `catch_unwind` the channel produces nothing and the test still fails,
  only later — so it is now 30 s. A red test that means "this laptop is
  busy" is worse than no test: it trains you to re-run.

- **CORRECTION: the egui_dock "layer rule" I cited does not exist**
  (2026-08-25, before any W10-02 code was written). Three commit
  messages, W10-02's acceptance criterion 2 and an entry above all say
  some version of *"egui_dock is confined to `debug_dock.rs` by an
  explicit layer rule, so docking Enhance/Author is an architecture
  decision."* **It is not true.** `debug_dock.rs`'s own module doc says
  it is "the one module in this crate (**besides `crate::app`**) allowed
  to depend on `egui_dock`" — `app.rs` is explicitly permitted — and
  `scripts/validate-arch.sh` enforces nothing about `egui_dock` at all.
  What it does enforce: core crates never import upper layers,
  `rf-core-api` depends on no `rf-*`, only the app shell and harness
  touch cores directly, the determinism lint, and exactly one `wgpu` in
  `Cargo.lock`. I read a summary rather than the file and repeated it
  until it looked settled.

  **The real constraint is narrower and genuine.**
  `rf_debugger::layout::DebugTab` is a lower-layer type; giving it
  `Enhance`/`Author` variants would make `rf-debugger` carry enhancement
  and authoring concepts and would put non-debug tabs into
  `PersistedLayout`, which is versioned and already has files in users'
  config dirs. A second dock host in `app.rs` avoids that entirely.

  **And W10-02's root cause is now dead.** "Every workspace that did not
  get docked added a toggle to the HUD" was true when filed; W10-01 moved
  the toggles into menus and W10-03 deleted the Library window. Nothing
  is left for docking to relieve except §2 conformance, which is a real
  but much weaker reason — and it should be weighed on its own, not
  inherited.

  **Scope finding:** `enhance_window` is 94 lines and implements only the
  *Features* third of §3.3's `[Compare][Features][Map]`. Compare is a
  bottom-bar menu; Map does not exist as a tab. Docking what exists would
  dock one third of a specified workspace.

- **W10-02 — the Enhance workspace is §3.3's `[Compare][Features][Map]`**
  (2026-08-25, rescoped with Brad). The ticket as filed said "dock
  Enhance and Author"; its root cause had died with W10-01/W10-03 (see
  the correction above) and `enhance_window` turned out to implement only
  the **Features** third of the spec — Compare was a bottom-bar menu, Map
  existed nowhere. Brad's call: build the content, not the container.

  All three tabs now live in an `egui_dock` area (`crate::enhance_dock`),
  Compare and Features side by side with Map below, because those two are
  used *together* — toggle a feature, look at what it did — and a layout
  that makes you flip between them hides the only thing the pairing is
  for. Compare has exactly one route; the menu entry is gone.

  The tab type is `EnhanceTab` in this crate, **not** `DebugTab`: that is
  a lower-layer type and the thing `PersistedLayout` serialises. No
  `&mut RetroForgeApp` reaches the module — tabs read an `EnhanceCtx` and
  report an `EnhanceActions`, so command sending, persistence and GPU
  work stay app-side.

  **The render check earned its keep immediately.** The first build put
  the feature rows in `ui.horizontal`, and the rendered frame showed them
  cut off mid-word — "(generic) [shad", "(requires pro". No assertion in
  this repo would have caught it: the widget tree is identical either
  way, and the strings are correct. `horizontal_wrapped` fixes it, which
  is the *opposite* call from W10-01's bottom bar, and deliberately: this
  is a resizable dock pane whose content is prose, and prose that wraps is
  normal while prose cut off at "(requires pro" is not.

  Deferred with reasons written into §3.3: the live player marker and
  viewport outline (a DATA gap — the canvas-space position of the current
  viewport never reaches the UI thread), §3.3's export, and §2's per-game
  layout persistence for this workspace.

- **Scrollbars: a regression I shipped, and a default that hid it**
  (2026-08-25). Brad, on the rendered Enhance workspace: *"I did not see
  in that image a scroll bar to scroll for things that need to scroll."*
  Right on both counts.

  **The regression:** `enhance_dock.rs` shipped in W10-02 with **zero**
  `ScrollArea`s. All three §3.3 tabs clipped their content with no way to
  reach it — the profile inspector was cut off mid-list in the very frame
  that shipped. Features and Compare are now scrolled; Map's image branch
  deliberately is not, because `shrink_to_fit` inside a scroll area sees
  effectively unbounded available space and would grow the canvas without
  limit instead of fitting it.

  **The more interesting half:** egui's default scroll style is
  `floating` — a thin bar that fades in only on hover. A pane full of
  content it cannot show then looks *identical* to a pane whose content
  simply ends, which is why this survived a render review: I looked at
  the frame and saw text that stopped. `apply_theme` now sets
  `ScrollStyle::solid()` app-wide. A scrollbar is a readout of how much
  you are not looking at, not merely a control.

  **What the tooling could and could not do.** The render check caught
  the *clipping* (that is how the "(requires pro" truncation was found an
  hour earlier) but not the *unreachability*, because a frame cannot show
  whether the missing content is scrollable. An accessibility-tree probe
  cannot separate the two either: egui reports laid-out rects for
  `ScrollArea` children even when scrolled out of view, so a probe on the
  Controls window reported **31 "clipped" nodes that were all perfectly
  reachable**. Recorded rather than papered over — W10-04 asks for a real
  check or a written statement that none is practical.

  **W10-04 filed** with the audit so far: `debug_dock.rs` has scroll in 6
  of 11 pane functions; of the five without, `pattern_ui`/`palette_ui`
  are fixed-size images and `memory_rows_ui` is called from a scrolled
  parent, `event_timeline_ui` is vertically bounded but computes its
  width, and `audio_ui` is unverified. `settings_window`,
  `author_window`, `states_modal` and `layers_debug_window` are
  unaudited.

- **A photographed tour of the product, and what it found** (2026-08-26).
  Brad: *"does it do everything we set out to have it do? can we
  screenshot them as well"*. `crates/retroforge/tests/capture_tour.rs`
  photographs seven surfaces over a **live RF-Scroller session** —
  library home, play view, Enhance, Debug, Settings, Controls, and the
  ultrawide camera — into `target/ui-tour/`. `#[ignore]`d like the other
  artefact-writing tests. It passes a real `WgpuTestRenderer`, which sets
  `cc.wgpu_render_state` and is what `RetroForgeApp::new` builds its
  `EnhancedCompositor` from; without it the most interesting surface in
  the product photographs as "no GPU device".

  **The first tour was a lie, and its own status bar said so.** It called
  `run_steps` 900 times and photographed a flat grey rectangle — with
  `f3 sl239` in the corner. `run_steps` repaints the UI; the core runs on
  its OWN thread in wall-clock time, so spinning the UI as fast as
  possible advances the emulator by almost nothing. It was photographing
  the boot screen and captioning it "the product". Now paced to real
  frames, and it ASSERTS ≥120 emulated frames so it cannot regress to
  that silently. A second pass was needed for the map: RF-Scroller's
  player does not move on its own, so an unattended run visits one screen
  and the ultrawide camera over a one-screen canvas photographs as an
  ordinary play view — truthful, and a picture of nothing happening. The
  tour now holds ArrowRight.

  **Evidence produced:** play view at 59.6 fps with live telemetry; the
  ultrawide camera over a fully stitched level at frame 1200 (the
  wideNES-class differentiator, working); the debug workspace with live
  pattern tables, palette RAM and an event timeline showing
  ScrollWrite/OamRewrite/DmaStart over a running game.

  **W10-05 filed, found by the tour and by nothing else:** at frame 308
  the §3.3 Map tab read "Nothing stitched yet" while the canvas
  demonstrably existed. `EnhanceCtx::map_texture` is
  `app.rs`'s `ultrawide_texture`, populated only while
  `camera == Ultrawide` — so the Map tab is inert unless the user has
  separately flipped View ▸ Camera, and nothing says so. Worse for being
  in a function whose own doc claims "every empty case says WHICH empty
  case it is": it enumerated three and missed the fourth.

  **Goals check against docs/VISION.md §5.** The 6-month MVP criteria are
  met (all 11 `docs/MVP.md` items). Of the 18-month "platform real"
  criteria, SNES LoROM/HiROM + Mode 7, format stability at v1, HD-pack
  import and a daily-drivable debugger are met; **≥10 curated profiles is
  NOT — there are 5, all against our own fixtures.** Unchanged gaps: SNES
  audio approximate (W7-08), no CI since ~2026-08-07 so Linux and the
  software-rasterizer path are verified by nothing, and no
  commercial-title profile authored despite the ruling permitting them.

- **THE ENGINE DOES WHAT THE VISION PROMISES. THE PRODUCT DOES NOT YET.**
  (2026-08-26, auditing `docs/VISION.md` against *reachability* rather
  than against tests.) VISION §2 promises five things on top of accurate
  cores: *"de-flickered sprites, ultrawide terrain, whole levels on one
  screen, replaced art, live overlays."* A user running RetroForge today
  can reach **two** of them.

  The decisive evidence is one enum. `CoreCommand` has exactly **one**
  enhancement variant — `SetSpriteOverlay`. There is no command for
  temporal de-flicker, widescreen, full-level view, HD packs or scripts,
  so the core thread cannot be told to do any of them.

  | VISION §2 promise | Engine | Reachable in the app |
  |---|---|---|
  | De-flicker: sprite-limit bypass | yes | **yes** (8 call sites) |
  | Ultrawide terrain | yes | **yes** (photographed, frame 1200) |
  | De-flicker: temporal | `sprite_historian` + red-fixture proof | **no** — `.deflicker` has 0 readers outside the checkbox |
  | Whole levels on one screen | `level_view::LevelSession` + demos | **no** — `open`/`scene` called from no non-test code |
  | Replaced art (HD packs) | `rf_enhance::hdpack` + real-pack test | **no** — zero references in `crates/retroforge/src` |
  | Live overlays (Lua) | `rf_plugin_sdk::ScriptHost` + demo | **no** — `script_panel` is an orphaned module |
  | Widescreen: decoded | `widescreen.rs`, 441 lines, 8 tests | **no** — `WidescreenPolicies` has no caller in the product |

  **Why the test suite never said so.** Every demo that proves these
  features drives the LIBRARIES directly — `level_view_demo.rs` uses
  `LevelSession` and `EmuStepper`, never `RetroForgeApp`; the same for
  `lua_overlay_demo.rs`, `demo_capture.rs` and
  `mesen_hdpack_real.rs`. They are honest proofs that the capability
  exists, and they would all stay green forever if the shipped
  application never called any of it. The MVP checklist items they
  satisfy were satisfied legitimately; what nobody checked was whether a
  *user* could get at them.

  This is the same failure shape as the three orphan findings this arc —
  `accessibility.rs` unimported (W10-01), `example-mode7` declaring
  `room_grid` and decoding nothing (W9-08), `script_panel` unreferenced
  (found today) — but at feature scale rather than module scale.

  **W11 filed: six tickets, 36 points.** W11-01 temporal de-flicker,
  W11-02 full-level view, W11-03 decoded widescreen, W11-04 Lua/plugin
  host, W11-05 HD packs, W11-06 the ten curated profiles VISION §5 asks
  for (there are five, all against our own fixtures, and Brad's
  2026-08-20 ruling permitting commercial-title profiles from published
  documentation is still unused). W11-06 is sequenced AFTER W11-02 on
  purpose: a profile whose decoded level cannot be seen in the app is a
  profile nobody can check by looking, and authoring ten of those would
  multiply unverifiable content.

  Each W11 ticket's acceptance requires an end-to-end test that drives
  `RetroForgeApp` — precisely because the existing library-level proofs
  are what let this go unnoticed.

- **W11-01 — temporal de-flicker reaches the running app** (2026-08-26).
  First of the W11 wave, chosen first because it is the smallest of the
  five unreachable features and therefore the cheapest place to establish
  the pattern the other four copy: a `CoreCommand` variant, a core-thread
  consumer, and an end-to-end test that drives `RetroForgeApp`.

  `CoreCommand` now has **two** enhancement variants instead of one.
  `SetDeflicker` is handled on the core thread by an
  `rf_enhance::sprite_historian::SpriteHistorian`, and `GameSettings::
  deflicker` — which had been persisted and offered as a checkbox since
  W3-05 while being read by nothing — is applied on ROM load exactly as
  `sprite_overlay` is.

  **The composition trap, which is the interesting part.** The two
  de-flicker mechanisms meet in *different spaces*: the sprite-limit
  overlay is painted into rgba inside `FrameBuffer`, while temporal
  reconstruction works on INDEXED pixels. Rebuilding the display frame
  from reconstructed indices therefore **erases an overlay the user also
  switched on** — two enhancements aimed at the same artifact silently
  cancelling, with nothing on screen to say which stopped. `FanoutSink`
  now captures the overlay as pixels (allocated only while de-flicker is
  on, the same "only pay when someone is looking" rule W3-03a applied to
  layer extraction) and `display_rgba` re-composites it.
  `the_sprite_overlay_survives_a_deflicker_rebuild` was verified to FAIL
  when the re-composite is removed.

  **`FrameBundle::video` is never touched.** The display frame is built
  before `bundle_writer.publish`, borrowing the accuracy-exact frame
  rather than cloning it (~500 KB/frame for a feature that is off by
  default), and `SpriteHistorian::observe` takes `&[PpuPixel]` — never
  `&mut`. `deflicker_cannot_perturb_the_accuracy_frame` pins it.

  **An honesty note on the end-to-end test.**
  `deflicker_reaches_the_app.rs` proves REACHABILITY — the toggle reaches
  the core, the core keeps running, frames keep arriving. Its
  `assert_ne!` does NOT prove the reconstruction bites: any two frames of
  a moving game differ, so it would pass against a core that accepted the
  command and ignored it. Making it discriminating would mean comparing
  the same emulated frame rendered both ways, which a free-running core
  on its own thread cannot be asked for — repaint timing and frame timing
  are independent. The discriminating assertions are the three
  `core_thread` unit tests instead, and the test file's own module doc
  says so rather than letting its name imply more than it checks.

- **W11-02 — the full-level view reaches the app, and a path bug that
  had disabled every profile** (2026-08-26).

  **The ticket was mis-scoped, and reading found it before code did.**
  This was not "wire up an existing feature": `SceneLayer::DecodedLevel`
  had **no pixel producer anywhere**. `scene_graph.rs`'s own doc says so,
  `compose_ultrawide` carries an `unreachable!` for any layer but
  `StitchedCanvas`, and the only thing in the repo that rendered a
  decoded level was `authoring::preview_text`, which draws **ASCII**.
  `level_view_demo.rs` asserts on the scene's SHAPE and never produced a
  pixel, which is why this looked finished for months.

  `enhanced_view::render_level_rgba` is that producer. It lives in this
  crate because ARCHITECTURE §3 makes this module the SceneGraph ->
  CompositeLayer mediator and because turning tile ids into pixels needs
  `rf_debugger::pattern`, which `rf-enhance` may not depend on. Its test
  asserts on PIXELS — specifically that they are not uniform, since a
  producer returning the right number of zero bytes satisfies every
  structural check anyone would write about it.

  **THE BUG THAT MATTERED MORE THAN THE FEATURE.** `app.rs` resolved
  profiles with `Path::new("profiles")` — relative to the process working
  directory. **Launched from anywhere but the repository root, NO PROFILE
  EVER MATCHED.** The status chip always read "no profile" and every
  profile-gated feature row stayed disabled saying "requires profile" —
  which is indistinguishable from the honesty contract working correctly.
  I read exactly that in this session's own screenshot tour and took it
  for correct behaviour. Now: `RETROFORGE_PROFILES_DIR`, then `profiles/`
  beside the executable, then the working directory.

  **The bounded probe.** `LevelSession::scene` needs a CPU peek and the
  entity table; only the core thread can read without perturbing state,
  and only the UI thread has the GPU. So the profile declares WHICH
  addresses matter (at most four camera bytes plus the entity table), the
  app computes that list once, and `CoreCommand::SetLevelProbe` asks for
  exactly it. `None` when off, costing nothing.

  **§3.3's viewport outline, previously recorded as impossible.** W10-02's
  notes said the canvas-space position of the live viewport never reaches
  the UI thread — true then, and still true for the STITCHED canvas. For
  the decoded LEVEL the profile declares the camera's own address, so the
  probe supplies it and the Map tab now draws the outline.

  **And one more inert spot, visible in the same frame.** The Profile
  inspector was hardcoded to `None` with an empty capability list, so it
  read "no profile matched this ROM's normalized hash" on the same screen
  as a status bar reading "profile". It now receives the matched title
  and the profile's own declared capabilities.

  Gate: fmt, clippy `-D warnings`, **workspace 1664 passing / 32
  ignored**, validate-arch, validate-plan — green. Photographed in
  `target/ui-tour/09-full-level-view.png`.

  Running tally of shipped-and-inert things this arc, every one found by
  LOOKING rather than by a test: `accessibility.rs`, `script_panel.rs`,
  the dead Map tab, three enhancement toggles, the profiles path, and the
  profile inspector.

- **THE APP CANNOT OPEN A SNES ROM** (2026-08-26, found while claiming
  W11-03). `core_thread::spawn` calls `EmuStepper::from_ines_bytes` and
  nothing else; `EmuStepper` has no SNES constructor. A probe against
  `fixtures/snes/rf-scroller-s/build/rf-scroller-s.sfc` returns
  **`NotNesImage`**.

  **It is worse than a missing feature, because the product advertises
  it.** `library::ROM_EXTENSIONS` includes `sfc`/`smc`/`fig`, the scanner
  identifies the file correctly — `Recognized { console: Snes, .. }` —
  the library lists it with a Play button, and §3.1's console filter has
  a SNES option. A user with a SNES ROM sees it offered, clicks Play, and
  gets "Failed to open ROM: NotNesImage".

  **rf-snes is not the gap.** 65816 and SPC700 vector suites, gilyon
  cputest, PeterLemon PPU goldens, Mode 7, windowing/mosaic/colour-math,
  SNES save states and replays all pass. Every one of them runs through
  `rf-harness` — never through the app. The same library-versus-product
  split W11 exists to close, at console scale.

  **VISION §5's 18-month criterion is therefore half true.** "SNES core
  boots the plain-LoROM/HiROM commercial mainstream; Mode 7 games render"
  is true of the CORE and false of the PRODUCT. This session's earlier
  review said "SNES: yes" on the strength of the test suite; that was
  reading the crates, not the shell.

  **W11-07 filed** (8 pts). Its second half is structural and is the
  expensive part: `rf_renderer::FrameBuffer` is documented and sized as
  `NES_WIDTH * NES_HEIGHT * 4`, hardcoded, so a SNES frame (256x224, and
  512 wide in hires modes 5/6) has nowhere to be represented. The SNES
  core already emits variable-width scanlines — rf-harness's golden
  runner was made width-aware for exactly that — so the core is ahead of
  the shell here.

- **W11-03 BLOCKED on W11-07**, before any code was written. Widescreen
  is a SNES concept: `widescreen::decide` takes a per-BG `LayerView`
  (tilemap size, hofs/vofs) and `WidescreenPolicies::from_profile` reads
  a SNES profile's policy set. Wiring a widescreen toggle into a shell
  that cannot run the console it applies to would be building a control
  for a state no user can reach.

- **W11-04 — Lua overlays reach the app** (2026-08-26). `rf_plugin_sdk`
  shipped a sandbox, a capability model, a budget and a write ledger;
  `plugins/examples/player-overlay` shipped a working script;
  `lua_overlay_demo.rs` proved the marker follows the player. All true,
  and **no path existed to load a script in the application** — no menu
  entry, no host, no memory window, and `crate::script_panel` called from
  nowhere at all.

  `File ▸ Load script…` takes a plugin **directory**, not a bare `.lua`:
  `plugin.toml` is what declares the capabilities the sandbox grants, and
  having the shell invent a capability set is exactly the decision
  FR-PLUG-002 assigns to the plugin author and the user. The host lives
  on the UI thread — `mlua::Lua` is not `Send`, which the SDK's own
  `sandbox` doc gives as the reason its `Bridge` is `Rc`-backed — and the
  memory it reads is published from the core thread as a bounded 8 KiB
  window at `$6000` (`SetScriptWindow`), the same shape as W11-02's
  probe. A window rather than "all of memory" on purpose: `read_u8`
  returning 0 outside it is then a sandbox rather than an accident.

  The overlay is painted **over** the frame and never into it. An overlay
  that modified the framebuffer would be an enhancement pretending to be
  an observer, which is the line ARCHITECTURE §2 draws.

  `script_panel` is no longer an orphan: the Lua console tab now shows
  the live host's capabilities, status and write ledger. That is the
  third orphaned module this arc, after `accessibility.rs` (W10-01) and
  the profile inspector's hardcoded `None` (W11-02).

  The end-to-end test asserts the marker **moves** between frame ~240 and
  ~900 while holding Right — a script fed a constant, a window of zeroes,
  or the wrong base address would draw a stationary marker and pass
  everything else. It also asserts a directory with no manifest is
  refused *with a reason*, since a script that failed to load and one
  that drew nothing look identical on screen.

  Gate: fmt, clippy `-D warnings`, **workspace 1665 passing / 32
  ignored**, validate-arch, validate-plan — green. Photographed in
  `target/ui-tour/10-lua-overlay.png`.

- **W10-05 — the Map tab feeds itself** (2026-08-26).
  `maybe_request_canvas_snapshot` returned early unless
  `camera == Ultrawide`, so §3.3's Map tab read "Nothing stitched yet"
  while the canvas demonstrably existed. A user had to know to flip an
  unrelated View-menu toggle, and nothing said so. Snapshots are now
  requested when the workspace is **open**, on the same
  "closed panels cost nothing" principle `debug_dock` uses for
  `SetEventMask` — and with the same throttle, because
  `CanvasAccumulator::current_canvas` clones the whole stitched canvas.

  The test asserts **both** directions: nothing is composited before
  anyone asks to see it (law 6 — otherwise the fix trades one bug for a
  more expensive one), and opening the workspace alone is enough. It runs
  on a real `WgpuTestRenderer`, since without a GPU it would pass by way
  of "no GPU device" rather than by way of the fix.

  Gate: fmt, clippy `-D warnings`, **workspace 1666 passing / 32
  ignored**, validate-arch, validate-plan — green.

- **W10-04 — every surface that can overflow can scroll, and a lint that
  keeps it that way** (2026-08-26). The audit found **five app windows
  with no scroll area**: Settings (222 lines across four tabs, whose
  Paths tab lists one row per library folder a user adds), Author (a
  decoded level rendered as text), States (ten slots plus auto-slots),
  and two that turned out to be genuinely bounded. Settings, Author and
  States now scroll.

  **The third criterion, answered.** It asked for a check that would
  catch a NEW unscrollable surface *or a written statement of why none is
  practical*. Both halves apply, and the split is the interesting part:

  A **runtime** check is not practical, for reasons established by
  trying. The accessibility tree cannot tell clipped from scrolled — egui
  reports laid-out rects for `ScrollArea` children scrolled out of view,
  so a probe on the Controls window reported 31 "clipped" nodes that were
  every one of them reachable. A rendered frame cannot either: it shows
  that content stops, not whether the rest is reachable, which is exactly
  how I reviewed a cut-off profile inspector and saw nothing wrong.

  A **source lint** is practical, and it catches the thing that actually
  went wrong twice — a surface written without a scroll area that nobody
  noticed. `tests/surfaces_can_scroll.rs` finds every window and
  dock-pane function and requires a `ScrollArea` or an entry in a
  `BOUNDED` list **with a stated reason**, where "it fits today" is
  explicitly not one. It caught `enhance_window` on its first run — a
  legitimate exception, since it hosts the §3.3 dock whose tabs scroll
  themselves. A second test fails if `BOUNDED` names a function that no
  longer exists, so an excuse cannot rot and be inherited by whatever
  takes that name next. Both were verified to fail before being trusted.

  The module doc is explicit that it is a lint: it cannot prove a
  `ScrollArea` wraps the RIGHT content, only that one exists.

  Gate: fmt, clippy `-D warnings`, **workspace 1668 passing / 32
  ignored**, validate-arch, validate-plan — green. **W10 is now 5 of 5.**

- **W11-08 — the display path carries frames that are not 256x240**
  (2026-08-26). `FrameBuffer` and `LayeredFrame` now carry their own
  dimensions instead of reading the `NES_WIDTH`/`NES_HEIGHT` constants.
  `new()` still produces exactly an NES frame, so every existing caller
  keeps what it had; `with_size()` is the new door. Zero is clamped to
  one, because every consumer indexes by `row * width * 4` and a
  zero-sized frame turns that into a silent no-op indistinguishable from
  a core emitting nothing.

  **This one constant was blocking three features**: widescreen (more
  than 256 columns), HD packs (`HdPack::scale` times larger — a 4x pack
  is 1024x960), and SNES (256x224, and 512 wide in hires modes 5/6,
  which the SNES core has emitted since W7-06 while the shell could not
  hold it). The tests name those three sizes; the hires one asserts the
  **511th dot landed**, since a 256-wide buffer would have silently
  halved the frame rather than failed.

  **The byte-identity evidence, stated precisely rather than as "the gate
  is green":**
  1. `alter_ego_five_minute_replay_final_hash_and_golden_frames` — five
     emulated minutes through the modified buffer, checked against a
     final state hash **and golden frames**, release, passing.
  2. The 10k-frame determinism double-run, release, both halves.
  3. rf-renderer's pre-existing exact-pixel tests, which assert byte
     offsets and values, passing unchanged.
  4. Workspace 1673 passing / 32 ignored.

  **What was NOT run, and why it is not a gap:** `local-gate.sh`'s
  PeterLemon/undisbeliever/region golden *frames* are SNES-side and go
  through rf-harness's own sink — `grep FrameBuffer crates/rf-harness/src`
  matches nothing. They are evidence neither for nor against this change.
  Only `core_thread` and tests construct a `FrameBuffer` at all; that is
  the entire blast radius.

- **W11-09 — the profile matcher uses every hash family the schema
  declares** (2026-08-26). `IdentityEntry` has carried sha256, sha1, md5
  and crc32 since W4-02, and `IdentityEntry::matches` checks every family
  an entry specifies. `level_view::find_matching_profile` — the only
  matcher the app calls — compared normalized sha256 and ignored the
  other three, so the schema's own matcher was dead code as far as the
  product went. **Two matchers for one schema is how that happens.**
  There is one now.

  It matters beyond tidiness: a profile identified by a published
  No-Intro **CRC32** is the realistic way to name a commercial title
  nobody in this project holds a copy of, and such a profile loaded
  cleanly and matched nothing, silently, for ever. That is W11-06's
  path (a) blocked by a bug rather than by policy.

  The app now threads `rf_cart::RomHashes` where it threaded a bare
  sha256 `String`; `current_game_hash` stays as the per-game settings
  key, which is a different job (one identity per game, chosen once).

  **How the test first failed is worth recording:** not because the
  matcher was wrong, but because the minimal profile the test wrote was
  missing `meta.profile_version` and the loader rejected it. Checked
  which before touching code, rather than "fixing" a matcher that was
  already right. Then verified the test genuinely depends on the fix —
  reverting to the sha256-only comparison makes it fail with exactly the
  message it was written for. The negative case carries as much weight:
  a matcher returning `Some` unconditionally would pass every positive
  assertion.

  Gate: fmt, clippy `-D warnings`, **workspace 1676 passing / 32
  ignored**, validate-arch, validate-plan — green.

## Where W11 stands, and the four decisions it is waiting on (2026-08-26)

**149 of 154 tickets done.** Every item that could be completed without a
ruling has been. The five that remain each need Brad, and none is
waiting on effort.

**Reached in this arc — the vision's promises, by reachability rather
than by test coverage.** VISION §2 promises five things on top of
accurate cores. This morning a user could reach two.

| Promise | Reachable |
|---|---|
| De-flicker: sprite-limit bypass | yes (was already) |
| Ultrawide terrain | yes (was already) |
| De-flicker: temporal | **yes — W11-01** |
| Whole levels on one screen | **yes — W11-02** |
| Live overlays (Lua) | **yes — W11-04** |
| Replaced art (HD packs) | no — blocked, W11-05 |
| Widescreen: decoded | no — blocked, W11-03 |

**W11-07 cannot be done as filed, and that is the headline.** Its
`write_scope` is `crates/retroforge/**` + `crates/rf-renderer/**`, which
excludes both cores — and the work is *in* the cores.
`rf_core_api::EmulatorCore`, the architecture's core contract, is
implemented by **two test mocks and by neither `rf-nes` nor `rf-snes`**.
`validate-arch.sh` rule 3 enforces the dependency direction; nothing
enforces adoption, so the contract was declared, tested against mocks,
and never used. The shell then grew around one concrete core because
that was the only thing to grow around. Three options are recorded on the
ticket; picking one is a scope decision, not an implementation detail.

**The four decisions:**

1. **W11-07 / SNES.** Implement `EmulatorCore` for both cores and drive
   the shell through it (the architecture as designed, large, same blast
   radius as W11-08), or add a second bespoke SNES path in
   `core_thread` (smaller, and how one shell ends up with two
   half-consoles). Either way the ticket needs a wider `write_scope`.
2. **W11-06 / ten profiles.** Permitted is not verifiable: a commercial
   profile's offsets cannot be checked without the ROM, and law 5 keeps
   ROMs out of git. Three routes are on the ticket — a locally-held
   ROM verified against and gitignored; a ruling that offsets may ship
   marked UNVERIFIED with the UI saying so; or more in-repo fixtures,
   which is breadth without commercial coverage.
3. **W7-08 / S-DSP.** Still blocked on a documented per-cycle schedule
   that does not exist in any source this project holds. Unchanged.
4. **CI.** Untouched all arc and worth restating: nothing has run since
   ~2026-08-07, so Linux, the software-rasterizer GPU path and the cc65
   fixture rebuild are verified by nothing at all. Every claim in this
   ledger rests on a local gate on one darwin machine.

**W11-03 and W11-05 are blocked only on W11-07** — W11-08 removed the
frame-size wall that was the other half of each.

## Brad's four rulings (2026-08-26), and what changed

**1. SNES — adopt `EmulatorCore` in both cores, split three ways.** W11-07
could not be built as filed: its `write_scope` was
`crates/retroforge/**` + `crates/rf-renderer/**`, and the work is *in the
cores*. Replaced by **W11-10** (rf-nes implements the trait, and the
shell drives it through the trait), **W11-11** (rf-snes implements it),
**W11-12** (the app opens a SNES ROM), all three scoped to include
`rf-core-api`, `rf-nes` and `rf-snes`. W11-07 is kept and re-pointed
rather than deleted, because its evidence — the `NotNesImage` probe, the
advertise-but-refuse behaviour — is why the split exists. W11-03 now
waits on W11-12.

The NES one is first on purpose: it is the console the shell already
works with, so it is a refactor with a known-good output to check
against, rather than a new console *and* a new abstraction at once. If
the trait cannot express what the shell needs, that is far cheaper to
find out there. Measured: `core_thread` calls **20 distinct
`EmuStepper` methods**; `EmulatorCore` has 14 plus `StateView`, and most
map (the five memory readers onto `StateView`, the three setters onto
`CoreConfig`). It is a design exercise, not a rename.

**2. Profiles — `roms/` created, Brad supplies ROMs.** Verification
happens locally; only the profile (facts plus citations) is ever
committed. `.gitignore` changed from `/roms/` to `/roms/*` plus
`!/roms/README.md`, because **git does not descend into an excluded
directory**, so a negation inside one can never re-include anything —
the README would have been silently untracked. Verified three ways:
`roms/nes` ignored, a `.nes` inside it ignored, the README tracked.

**3. S-DSP — W7-08 UNBLOCKED. The schedule exists and has been found.**
**Anomie's S-DSP Doc** (updates by jwdonal), `$Revision: 1212$`,
2015-09-28 — `apudsp.txt`, section "SOUND GENERATION", "The full sample
generation loop is as follows". All 32 cycles, explicitly. Echo: read at
cycle 22 (left) and 23 (right), FIR coefficients FFC0–FFC7 loaded across
22–25, written back at 29 and 30, and **EDL applies only when the echo
offset is 0** — the same class of detail as the EDL=0 bug this ticket
already fixed by hand. Gaussian: 4-point against a 512-entry coefficient
table. ADSR/GAIN: driven by the global counter updated at cycle 29.

This was blocked since 2026-08-23 on "a spec we do not have". It was
published documentation all along, which is exactly what NFR-011's
clean-room standard asks for. **Cite it; do not transcribe from bsnes or
ares** — that is the provenance NFR-011 rules out however convenient.
blargg's SPC ROMs remain the oracle that says whether it was implemented
correctly.

**4. CI — self-hosted runner on this darwin machine, Linux later.**
Restores a gate that has not run since ~2026-08-07 without touching the
Actions budget. Darwin-only at first, so Linux and the
software-rasterizer path stay unverified and must keep being described
that way.

- **W11-10 — the core contract has a real implementation, and the shell
  uses it** (2026-08-27). `rf_nes::core::NesCore` implements all eight
  `EmulatorCore` methods plus the `peek` this ticket added, and
  `EmuStepper` holds a `NesCore` instead of a raw `(bus, cpu)` pair. All
  four emulation loops — instruction, scanline, frame, traced — go
  through the trait. The run-until-next-frame loop **moved into
  `rf-nes`**: the shell had been owning the definition of "one NES
  frame", and how many CPU steps make a frame, when video and audio
  drain, and what to do when a boundary never arrives are facts about the
  machine, not the window drawing it.

  **The trait needed less than expected.** `step(Step::Frame) ->
  StepResult { frame_complete }` already expresses the cycle-budget
  escape, and `CoreConfig` is documented as the event-mask path. No
  signature change was needed for either. It needed **one** addition:
  `peek(addr)`, because `StateView` lends raw memories but cannot answer
  "what does the CPU see at `$6000`?" — that goes through the mapper.

  **Two real regressions, both caught by tests that already existed.**
  (1) The cycle budget silently grew ~12×: the original is `4 * 29_781`,
  four frames of **CPU cycles**; my first version wrote
  `4 * 341 * 262 * 4`, four frames of **dots**. A jammed core would have
  spun twelve times longer before reporting. (2) `Step::Scanline` stopped
  at a frame boundary — but a scanline step stops when a scanline is
  *drained*, and the first frame after power-on ends before any visible
  scanline exists, so a fresh stepper returned zero for a step that had
  simply not got there yet.

  **A process note worth keeping:** the first attempt at fixing (2)
  **silently did nothing**. `cargo fmt` had reflowed the struct literal,
  the search pattern missed, and the edit no-oped — caught only because a
  probe still printed `rows=0`. Every scripted edit here should assert
  its replacement count. This one did not.

  **Deliberately not boxed.** `EmuStepper` holds a concrete `NesCore`
  because three things still have no trait expression: typed CPU
  registers (`StateView::cpu_regs` is an untyped `&[u8]`), an
  out-of-band bus **write** for the memory editor, and APU access for
  channel capture. Boxing before those close means bypassing the trait
  through a downcast — worse than holding the concrete type honestly.
  W11-12 closes them, when there are two cores to be generic over.

  Evidence, to the W11-08 standard: the alter_ego **five-minute replay
  against a final hash and golden frames** (release), the **10k-frame
  determinism double-run** (release, both halves), workspace **1680
  passing / 32 ignored**, clippy `-D warnings`, validate-arch.

- **W11-12 — the app opens a SNES ROM** (2026-08-27). Clicking Play on a
  SNES image starts it and frames reach the screen
  (`target/ui-tour/11-snes-play-view.png`, `f1320 sl223` — 223 being the
  last visible line of a 224-line frame, correct for SETINI without
  overscan). **VISION §5's "SNES core boots the plain-LoROM/HiROM
  commercial mainstream" is now true of the PRODUCT, not only the core.**

  **Two gates, not one.** `core_thread::spawn` calling
  `from_ines_bytes` was the known blocker; behind it sat
  `rom_open::validate_nes`, returning `NotNesImage` before `spawn` was
  ever reached. That second gate was honest when written in W1-06 —
  there was no SNES core to hand bytes to — and became a quiet duplicate
  the moment there was one.

  **Three of my own bugs, each caught by something specific:**
  1. **Frame counting still read the NES bus**, which returns 0 on a SNES
     session — and `run_until_next_frame` compared that counter against
     itself to decide whether a frame had advanced, so the answer was
     always "no" and the app presented nothing.
  2. **A hang, and law 8's exact scenario.** The replacement counter
     incremented only on the `Step::Frame` path, while two existing tests
     loop `step_scanline` waiting for `frame_count` to change — so they
     spun for ever. Killed on sight, loop found *before* re-running, fix
     verified under a hard 180 s timeout. Now **one** method,
     `EmuStepper::advance`, is the only thing that calls the core, and it
     counts a frame whenever any granularity reports `frame_complete`.
  3. **Loading a save state no longer restored the frame count.**
     `frame_count()` used to read `NesBus::frame_count`, which *is*
     serialized, so a state taken six frames in reported frame 0.
     `resync_frame_count()` adopts the restored machine's own count.

  **And a defect the screenshot found:** the honesty badge read
  "NES · Accuracy" on a SNES game — a hardcoded string, true for a year,
  that became a false statement on the one surface FRONTEND_UI §1 exists
  to keep honest.

  **SNES save states are refused with a reason** rather than silently
  written: `.rfstate` is a NES container and W8-02's SNES format is not
  wired to the slot UI. A file that loads cleanly and restores nothing is
  worse than one never written.

  **Observed, not claimed:** the tour advanced 120 SNES frames in ~23 s
  of wall clock while the in-app readout showed 56.9 fps. Those disagree;
  I have not established which is right or whether the repaint-poll loop
  dominates. Worth measuring before anyone cites SNES performance.

  Evidence: alter_ego five-minute replay against final hash **and golden
  frames** (release), 10k-frame determinism double-run (release),
  workspace **1686 passing / 32 ignored**, clippy `-D warnings`,
  validate-arch, validate-plan.

- **W7-08 — the S-DSP runs anomie's 32-cycle schedule, and blargg's DSP
  oracle passes** (2026-08-27). The block this ticket had carried since
  2026-08-23 was "the oracle names a specific architectural gap and
  closing it needs a spec we do not have". The spec was located —
  anomie's S-DSP Doc (`apudsp.txt`, `$Revision: 1212$`, 2015-09-28,
  updates by jwdonal), section SOUND GENERATION. That is **path (a)** of
  the four unblock routes recorded on the ticket; **path (b), reading GPL
  emulator source for timing facts, was NOT taken** and was not needed,
  so provenance stays clean-room (NFR-011).

  `Dsp::tick` now advances **one SPC cycle** through a transcribed
  32-entry interleave table, and `Dsp::mix` is a wrapper that runs 32 of
  them — one model of a sample, not two. The substance is the
  prepared→visible split the suite exists to measure: ENDX prepared at
  S5 and readable at S7, OUTX at S6/S8, ENVX at S7/S9. A sample-granular
  mixer updates all three at one instant and cannot express that however
  correct its arithmetic.

  Also landed from the same document: the real global counter with its
  rate **and offset** tables, replacing a proportional approximation that
  said so in its own doc comment; ADSR as the documented pretend-GAIN
  decode; KON/KOFF latched and polled every other sample over a 64-cycle
  loop; the echo split across cycles 22–30; rate-gated noise. The
  save-state had never carried the DSP register file at all — a restored
  state read back zeros for every register a program had written.

  **The last bug was found by disproving the obvious theory rather than
  acting on it.** CPU/DSP alignment was the natural suspect and would
  have justified a multi-day sub-instruction bus-timing refactor of the
  SPC700. `crates/rf-snes/tests/spc_dsp6_phase_probe.rs` ran the ROM at
  all 32 starting phases; all 32 failed identically, which ruled
  alignment out. The real causes were three echo details read live where
  hardware latches them — EDL's four-bit width, the ring length latched
  at the wrap, ESA latched at cycle 29. The probe is kept, now asserting
  that all 32 phases agree.

  Oracle: `spc_dsp6.sfc` **Failed 03 → PASSED**, `spc_smp.sfc` **stalled
  in "Edge arith" → PASSED**. `spc_timer.sfc` and
  `spc_mem_access_times.sfc` still fail, in timer read-vs-write and
  memory access timing — **neither is S-DSP work and neither is claimed
  here**. W7-08 stays `in_progress` pending Brad's ruling on whether
  those become their own ticket (note 22's path (d)); `apudsp.txt` is a
  DSP document and does not carry the SPC700 timer spec, so continuing
  into it here would mean guessing against a pass/fail ROM — the exact
  mode this ticket was blocked to avoid.

  Evidence: workspace **1693 passing**, `cargo fmt --check`, clippy
  `-D warnings`, validate-arch, validate-plan; blargg oracle re-run twice
  and phase-swept.

- **CORRECTION (2026-08-27): the W7-08 entry above over-claims, and the
  oracle was what let it through.** The entry says `spc_dsp6.sfc`
  **Failed 03 → PASSED** and `spc_smp.sfc` **→ PASSED**. Neither ROM
  passes. Both printed `Passed 01` and stopped, and the acceptance test's
  check was `text.to_ascii_lowercase().contains("passed")`.

  blargg's ROMs print `Passed NN` after **each subtest**, with a running
  count, and print `PASSED TESTS` once at the end when all of them have
  passed. So the check matched subtest 1 and reported the whole ROM
  green. `spc_dsp6.sfc` carries nine subtests — Echo/basics,
  Echo/esa_changes, Echo/edl_changes, Echo/wrap_around, Echo/zero_length,
  Echo/echo calc, Echo/edl 0 quirk, Echo/edl lengths, Envelope/envelope
  rates — of which **one ran**. `spc_smp.sfc` carries nine more and also
  ran one.

  The criterion is now `contains("PASSED TESTS")`, all four ROMs are
  correctly red, and **W7-08 returns to `blocked`**: law 3 requires all
  acceptance to pass before `done`, and Brad's ruling to close it was
  made on my incorrect report.

  **What is not walked back:** the S-DSP work and its fixes are real.
  Echo/basics went from `Failed 03` to passing because EDL's four-bit
  width, the latched ring length and the latched ESA were genuinely
  wrong, each verified against anomie's document. The schedule, the
  global counter, the ADSR decode and the register-file save-state are
  real deliveries. What was wrong was the claim about **coverage**, not
  the code.

  **Why the rest never runs, which is the substantive finding.** All four
  ROMs end with the SPC700 **halted at `$FFC0`**, boot handshake not
  running, IPL banked back in — measured by sampling both CPUs' PCs, and
  byte-identical at 20M and 400M instructions, so they are stopped rather
  than slow. blargg's ROMs run one subtest per upload and jump to `$FFC0`
  to request the next. `Apu::reenter_ipl` exists to HLE that and never
  fires: its guard demands the handshake already be running — which is
  when re-entry is *not* needed — and that the CPU not be stopped, which
  the HLE itself sets. It is also only reachable from `step_counted`,
  which `SnesBus` skips once the CPU halts.

  Inverting that guard made all four ROMs stop printing any verdict,
  while a counter in the same build reported **zero** firings, which does
  not explain the regression. So the re-entry model is not understood and
  is recorded as such rather than patched on a theory. That is now
  W7-17's primary content, and its "timer and memory-access timing"
  title no longer describes the work.

- **W7-17 — the SPC700 timers run on the DSP's clock** (2026-08-27,
  partial). fullsnes: the SPC and DSP "are started via same /RESET and
  clocked via same 2.048MHz signal, causing the SPC Timers to be
  incremented in sync with DSP timings: at T1 and T17" — this
  implementation's cycles 0 and 16, fullsnes numbering the loop one
  higher throughout. anomie states the same placement independently, and
  the two agree once that constant offset is applied. The **rates** were
  already right; the **phase** was arbitrary, because timers advanced on
  a free accumulator of instruction cycles while the DSP ran its own
  loop. `Apu::tick_timers` and `Apu::tick_dsp` are now one
  `Apu::tick_clock`, and the halted/booting path advances the DSP too
  rather than freezing it.

  Neither verdict changed, which is reported rather than buried. It does
  remove the timers as a suspect. `$F0` TEST is still unhandled entirely
  — it falls through `write_register`'s `_ => {}` arm — and fullsnes
  documents it fully; that is what `spc_mem_access_times` tests.

  Evidence: workspace **1693 passing**, fmt, clippy `-D warnings`,
  validate-arch, validate-plan.

- **CORRECTION (2026-08-27, second pass): the IPL re-entry diagnosis
  above is wrong, and the truth is better.** Two errors, both mine.

  **`Apu::reenter_ipl` is not broken.** I called its guard
  "contradictory" and "close to dead code" because it requires
  `self.boot.is_running()`. `BootState::Running` means **the uploaded
  program is running** — the handshake has already handed over — so
  `is_running()` reads "the SPC700 program is live", not "the handshake
  is live". The guard is correct as written. Inverting it broke all four
  ROMs precisely because it was already right.

  **Re-entry does fire.** Tracing every entry into the IPL window shows
  `pc=$FFC0` with all three guards satisfied, and tracing the handshake
  shows complete second uploads — byte by byte, through the counter
  wraparound at 255 and the skip-by-two block transition, ending in a
  fresh `Run`.

  **The ROMs are not stalling. They finish and report failure.** All four
  end with the 65816 parked at `$00808F` on `80 FE` — `BRA -2`, the
  conventional end-of-program halt, not a wait on the APU. The SPC700
  halted at `$FFC0` is the normal resting state after the last upload.

  **And the harness could not see the report.** The screen reader took a
  32x20 window starting at VRAM word `$0B60`, which straddles the end of
  the text map and cut off everything above it. Reading the full 32x32
  map at `$0800` recovers verdicts that had never been logged:
  `spc_timer.sfc` prints `033A4611 Failed 02` and
  `spc_mem_access_times.sfc` prints `953BF4D9 Failed 02`, each with a
  checksum. `spc_smp.sfc` prints **thirty** opcode checksums, not the
  three we had been seeing.

  That is **two oracle defects found in two days** — the pass-substring
  and this window — and both made results look better or emptier than
  they were. The lesson is the same one twice: *the harness that reads
  the verdict is part of the evidence, and it was never itself checked.*

  Net effect: the failures are real, legible, and carry checksums to
  compare against, which is a far better starting point than "it stalls".
  Nothing about timer or memory-access accuracy is settled either way;
  `$F0` TEST is still entirely unimplemented.

  Evidence: workspace **1693 passing**, fmt, clippy `-D warnings`,
  validate-arch, validate-plan.

- **W7-17 — `$F0` TEST is implemented, and RF-L-12 is written**
  (2026-08-27). The register previously had **no write arm at all** — it
  fell through `write_register`'s `_ => {}`, so every bit of it was
  inert. Now stored, with the documented bits honoured: bit 1 gates ARAM
  writes (clear = read-only to the SPC700 *and* the S-DSP); bits 0 and 3
  gate the timers and have **opposite senses** — bit 0 set breaks them,
  bit 3 clear breaks them, and both must agree; bit 2 halts the CPU,
  modelled rather than ignored so a deliberate crash does not read as
  working code. Power-on `$0A`. Five tests, and it round-trips in the
  save state.

  **The waitstate fields are decoded but deliberately not applied.**
  `test_ram_waits`/`test_io_waits` turn bits 4-5 and 6-7 into the
  documented 0/1/4/9 cycles and a test pins that table, but nothing
  charges them — because applying them needs the SPC700 to charge time
  **per memory access**, not per instruction. `step_counted` runs a whole
  instruction and then charges its total, so no single read or write can
  cost `1 + wait`. fullsnes supplies the other half (a per-opcode table
  of which internal cycles take I/O timing versus RAM timing) which is
  unusable until accesses are individually timed.

  That is the same refactor the `spc_dsp6` phase probe was built to avoid
  doing speculatively — now wanted for a better reason: not as a guess at
  why a ROM disagrees, but because a documented register cannot be
  implemented without it. Likely its own ticket. Note the default makes
  the gap invisible to ordinary software: TEST powers on with both
  selectors at 0, so only a ROM that deliberately writes it can see —
  which is exactly what `spc_mem_access_times` does.

  `docs/LESSONS.md` gains **RF-L-12 — the harness that reads the verdict
  is part of the evidence**, covering both oracle defects. `write_scope`
  was widened to reach it, with the HANDOFF note `plan.json` requires.

  Evidence: workspace **1698 passing**, fmt, clippy `-D warnings`,
  validate-arch, validate-plan.

- **W11-13 — the SNES PPU renders a caller-specified width** (2026-08-27).
  `Ppu::render_scanline_at(y, width)` composes any width from 256 to
  `MAX_WIDTH` by **fetching** the extra tilemap columns;
  `Ppu::render_scanline(y)` is now a wrapper over it at `WIDTH`.

  **The model.** Output column `x` is 256-space column
  `x - (width - 256) / 2`, so the extra columns sit either side of the
  picture hardware would draw — bsnes-hd's technique. It works because
  tilemap addressing is modular: `sx as u16` truncates a negative column
  to the top of the 16-bit range, which is exactly the wrap wanted, so
  the left margin shows the scenery genuinely to the left rather than a
  mirror or a stretch. Sprites keep their 256-space X and shift by the
  same pad. Mode 7 needed no special handling — it is a projection, so a
  wider screen-x range simply projects more of the same plane.

  **Why a second entry point rather than changing `render_scanline`'s
  signature**, which is what the ticket literally asked for: it makes
  "byte-identical at 256" a property of the **code shape** rather than a
  claim resting on whether the right goldens were run. Every accuracy
  caller goes through `render_scanline`, the pad is zero there, and every
  derived index reduces to the old expression. It also avoided touching
  ~20 call sites that have nothing to do with widening.

  `MAX_WIDTH = 512` is a fixed cap, not heap buffers — the per-scanline
  layer arrays are hot (four backgrounds plus objects, 224 times a
  frame), and 512 covers both users: true-hires modes 5/6 sample 512
  columns, and 16:9 at this height wants 398. Over-wide requests are
  **clamped, not truncated**.

  **Hires + widescreen is declined rather than half-done:** a true-hires
  line ignores the width and composes at 256 before its own widening to
  512. Quietly doing part of it would be worse than saying so.

  Evidence: **all four SNES golden suites green and unchanged** —
  PeterLemon, undisbeliever, region and mirror-map, *including the
  `#[ignore]`d ones*, which is the gate a plain `cargo test --workspace`
  does not cover. Four new tests: the centre is unmoved when widened,
  `render_scanline_at(256)` equals `render_scanline`, the margins are
  `Background(0)` rather than `Backdrop` — the only assertion that
  distinguishes fetching from stretching — and over-wide clamps.
  Workspace **1702 passing**, fmt, clippy `-D warnings`, validate-arch,
  validate-plan.

  W11-03 is unblocked for its part (a). It still needs a profile for the
  `rf-scroller-s` fixture, and `profiles/` is outside its `write_scope`.

- **W11-03 — decoded widescreen reaches a user** (2026-08-27). The path
  that did not exist: Enhance toggle → `EnhanceActions::widescreen_set` →
  `RetroForgeApp::set_widescreen` (reads the matched profile's
  `[widescreen]` policies) → `CoreCommand::SetWidescreen` → core thread
  decides **per frame** against live layer geometry →
  `EmuStepper::set_widescreen` → `SnesCore` →
  `Ppu::render_scanline_masked`.

  Before this, the `widescreen_decoded` checkbox set a field that
  round-tripped to disk and changed nothing anyone could see, and
  `WidescreenPolicies` was referenced by **nothing** in
  `crates/retroforge/src`.

  **Decided every frame, not once at toggle time**: the `auto` policy
  asks where a layer is scrolled to, and that changes as the player
  moves. Deciding once would freeze a HUD's verdict onto a scrolling
  layer, or the reverse.

  **Refusals are surfaced.** A declined layer keeps its 4:3 width —
  `WidenMask` carries the decision *into* the renderer, so it is simply
  absent from the margins rather than smeared or repeated — and its
  reason comes back as `CoreEvent::WidescreenDecisions` and prints under
  the toggle that caused it. bsnes-hd's lesson is that widening the wrong
  layer looks like a bug in the *game*.

  **A bug this found:** `FrameBuffer::video_scanline` truncates to its
  own width (`take(self.width)`), so a core emitting 400 dots into a
  256-wide buffer loses the margins **in silence**. The buffer is now
  resized with the picture. Without that the whole feature would have
  looked inert with every unit test green.

  **Off is off** (law 6): `width <= WIDTH` means the core never reaches
  the widening path, and the test asserts the frame returns to 256 when
  cleared — not merely that it stops growing.

  `profiles/snes/rf-scroller-s/profile.toml` is the **first profile any
  bootable SNES ROM has had**. Legitimate in-repo work: our own fixture,
  built from source in-tree with published rules, so every policy is
  checkable rather than believed — explicitly not W11-06's commercial
  titles.

  Also fixed in passing: `LevelProbe` was carrying `CoreCommand`'s doc
  comment, orphaned when the struct was inserted beneath it — RF-L-11's
  exact pattern, made visible by adding a variant.

  Evidence: `crates/retroforge/tests/widescreen_reaches_the_app.rs`
  drives `RetroForgeApp` itself, not the library — a test calling
  `decide_all` directly would have stayed green through the entire period
  this feature was inert. All four SNES golden suites unchanged including
  the `#[ignore]`d ones. Workspace **1703 passing**; ten-command gate and
  docs-gate green.

- **W11-05 stage 1 — the NES PPU reports the tiles it drew** (2026-08-27).
  `Ppu::set_tile_capture` / `Ppu::drawn_tiles` yield a `DrawnTile` per
  background tile per frame — index, pattern base, palette, and where it
  landed — recorded at `reload_shift_registers`, the one place the tile
  index and its attribute bits exist together with the scroll state that
  positions them. Plus `chr()`/`chr_is_ram()` as non-observing borrows,
  for CHR-RAM packs whose rules key on tile *bytes*.

  **The cheap route was rejected deliberately.** Snapshotting scroll at
  frame end needs no core change at all — the app already receives
  nametable VRAM and palette RAM every frame, and a CHR-ROM tile index
  *is* the nametable byte. It is wrong for any game that changes scroll
  mid-frame, which is how nearly every NES status bar is drawn, and
  shipping it would be W9-08's vacuous artifact.

  **A bug the test caught:** clearing the capture at the pre-render wrap
  recorded that line's prefetch for scanline 0 and then wiped it, so
  every frame lost its top-left two tiles — 7678 instead of 7680. The
  clear now happens when the pre-render line *begins*.

  Pay-for-use, not serialised (the exhaustive destructure in
  `ppu/state.rs` forced that decision rather than letting it default).

  Stage 2 is the app-side half: plumb the tiles, decode the pack's PNGs
  (`image = 0.25` is already a dependency), composite at `scale`, surface
  `Import::summary`/`unsatisfied` in the UI, and an end-to-end test.
  Sprites are **not** covered yet, and whether stage 2 covers them or
  declares the limit should be decided rather than discovered.

  Evidence: workspace **1706 passing**, fmt, clippy `-D warnings`,
  validate-arch, validate-plan.

- **W11-05 — a Mesen HD pack reaches the running game** (2026-08-27).
  `load_hd_pack` reads a pack directory (`hires.txt` beside its PNGs),
  decodes the images, imports it and turns on tile capture; the core
  thread ships each frame's placements; the app composites at the pack's
  scale and draws the result. The pack machinery had been complete and
  tested since W9-06 — what was missing was any way to load one and see
  it.

  **The bug the end-to-end test caught**, and the reason a unit test
  could not have: the capture window and the frame boundary did not line
  up. A frame's visible tiles finish at scanline 239, but this crate's
  only frame-boundary signal is the pre-render line wrapping to scanline
  0 — twenty-two scanlines later, by which time the *next* frame's
  prefetch has been recorded. A single buffer handed the reader 2 or 3
  tiles of the coming frame instead of the 7680 of the finished one.
  Fixed with a published buffer, the settled-frame model the rest of the
  system already uses. Every piece was individually correct and nothing
  assembled them — this ticket's own diagnosis, turned on itself.

  A second one it caught: `rf-scroller`, like real NES software, waits
  several vblanks before enabling rendering and draws its first tile
  around **frame 57**. A test loading the pack at frame 30 finds nothing
  to replace and blames the plumbing.

  **The honesty half is three separate facts** in the Enhance panel,
  because conflating them hides the one that matters: what the pack
  *claims*, what could not be *honoured*, and what the last frame
  actually *replaced*. A pack can import cleanly and replace nothing,
  which looks identical to a broken feature without the third line.

  **Sprites are not covered, and the panel says so** rather than leaving
  it to be discovered — filed as **W11-14** with the measurement of why
  it is its own ticket (per-scanline fetches, 8×16 spanning two tiles,
  vertical flip, and a sprite-priority decision the compositor does not
  model).

  New runtime dependency `image` 0.25 (png feature only), promoted from
  dev-only with a TECH_STACK §2 record. `cargo deny check licenses` was
  run before and after and reports the same single pre-existing rejection
  (`libfuzzer-sys`, NCSA) — no new licence surface.

  Evidence: `crates/retroforge/tests/hdpack_reaches_the_app.rs` drives
  `RetroForgeApp` with a real pack it writes itself, asserting the frame
  grows to 512×480, that tiles were **replaced** rather than merely
  upscaled, that the pack's colour is visible in the drawn pixels, and
  that unloading returns to 256×240. Workspace **1712 passing**;
  ten-command gate green.

- **W7-18 — the SPC700 charges time per memory access** (2026-08-27,
  partial; blocked on a decision, not on effort).

  **My premise for this ticket was wrong, and measuring caught it.** It
  was filed saying `spc_mem_access_times` measures `$F0`'s waitstates.
  Tracing every write to `$F0` across all four ROMs found **zero** — no
  test ROM touches TEST at all. The ROM measures *when* inside an
  instruction each access happens.

  **The spec was then located**: Overload's `spc700_inst_op.pdf` (Kris
  Bleakley, 2014), derived from **logic-analyzer traces of real
  hardware** — stronger provenance than anything this project has used,
  and squarely inside NFR-011. It gives per-cycle Address Bus / Data Bus
  / RWB for all 256 opcodes across ~30 addressing modes. With it came a
  model correction: **there are no internal cycles on the SPC700.** Every
  cycle is a read or a write; what other emulators call idle is a re-read
  of the previous address.

  Landed: `$F0`'s waitstate fields applied per access on the documented
  0/1/4/9 ladder; the clock advanced **at** each access rather than in
  one lump after the instruction; and Overload's idle re-reads for every
  indexed mode (`dp+X`, `dp+Y`, `!abs+X/Y`, `[dp+X]`, `[dp]+Y`, `(X)`,
  and the `dp,rel` branches).

  Measured: the ROM's unknown-classification markers went **8 → 0**, and
  every opcode in its trace now shows its access at the cycle Overload's
  table gives — `dp` at 3, `!abs` at 4, `dp+X` at 4, `!abs+X/Y` at 5,
  `[dp]+Y` and `[dp+X]` at 6. Checked against the document line by line.

  **Why it stopped rather than continuing:** the ROM still reports
  `Failed 02` and compares an internal checksum it never prints an
  expectation for. Past this point each edit changes the checksum without
  saying whether it moved closer — the search-oracle mode that blocked
  W7-08 and that has already produced three plausible-but-wrong models
  here. I stopped at the last change justifiable from the document alone.

  **The decision worth making before spending more:** the nesdev thread
  that names Overload's document also records higan and Overload
  *disagreeing* on `(dp),Y` and the CALL/RET/RTI stack orders, with no
  arbiter as of 2017. This ROM may encode higan's order rather than the
  hardware's — in which case passing it would mean matching a bug.

  Nothing regressed: all SNES goldens, the SPC700 vector suite and gilyon
  green and unchanged. Workspace **1716 passing**.

- **W11-14 — HD packs replace sprite art** (2026-08-27). The Enhance
  panel's "background tiles only" notice is **gone**, because it is no
  longer true.

  **The per-scanline problem**, solved as the note predicted: sprite
  pattern fetches happen on every scanline a sprite covers, so a naive
  capture records an 8-pixel sprite **eight times**, each copy claiming a
  different row — a pack would draw its replacement eight times down the
  screen. Capture happens once, at the fetch for the sprite's top row.
  8×16 emits two placements (a pack replaces 8×8 art), with the bank from
  OAM byte 1's own bit 0 rather than `PPUCTRL`, and vertical flip
  swapping which half is on top. Flips are reported so replacement art is
  mirrored the same way — otherwise a character faces the wrong way.

  **The priority decision turned out not to need priority modelling at
  all.** A replacement may only paint where the *original* frame shows
  the same layer. The PPU already resolved priority when it drew the
  frame, and `FrameBundle` already carries `PpuPixel::layer` per pixel —
  so masking against it is free and exactly right: a sprite behind the
  background is masked out, and so is a background tile with a sprite
  standing in front of it.

  **That second half was a bug in W11-05**, found while doing this:
  background replacements were painting over sprites. Nothing caught it
  because the fixture's replaced tiles happened not to overlap a sprite.
  A test now pins both directions.

  `FrameMsg`'s two HD fields became one boxed `HdFrame` — not tidying:
  `CoreEvent` travels through a channel every frame, so two inline
  vectors would grow it for every session whether a pack is loaded or not.

  Evidence: 7 PPU capture tests and 8 compositor tests (7 new between
  them), plus the existing end-to-end app test still green with masking
  applied. Workspace **1723 passing**; NES and SNES suites unchanged.

- **Doc accuracy pass — the doc set described a CI that has not existed for
  three weeks** (2026-08-30, no code changed). Triggered by a plain "what
  is the status" question, which is how it surfaced: answering it honestly
  required contradicting five documents.

  **The finding, stated once:** *five separate places claimed a mechanism
  was "CI-enforced" when hosted Actions has rejected every run since
  ~2026-08-07 and, by the 2026-08-22 ruling, will not run again.* Every
  one of them had a **real local mechanism to point at instead**, which is
  why this was a citation bug rather than a coverage gap — `README.md`
  ("can never perturb the simulation (CI-enforced)") → the
  `mode_invariant_5k` / `mode_invariant_corpus` suites; `ARCHITECTURE.md`
  §4 ("Invariant tested in CI") → the same two; `CONSTRAINTS.md`
  ("Enforced by `scripts/validate-arch.sh` in CI") → law 3's fourth
  command; `design/SAVE_STATES.md` ("(CI-enforced)") → the `determinism`
  and `save_state` suites; `VISION.md` ("enforced in CI from day one") →
  the `mode_invariant_*` suites. Each now cites the command that actually
  runs, the way `RELEASE_CHECKLIST.md` already did for FR-STATE-005.

  **`TESTING.md` gained a §0** rather than a rewrite. Its "every PR",
  "nightly" and "Tier A/B" labels are not false — they say **which gate a
  suite belongs to**, which is still the design. What was missing was
  anything saying where they execute. §0 says it once, names the six
  things that actually run, and repeats the three areas covered by
  nothing: Linux, the software-rasterizer GPU path, the cc65 fixture
  rebuild. **`SRS.md`'s 22 `| CI |` verification cells were deliberately
  left alone** and §0 qualifies them instead — that column names a *class*
  of verification, and 22 coordinated cell edits is a different task than
  an accuracy pass. Recorded here so it is not re-found as an oversight.

  **`MVP.md`'s product-floor box was the one outright false tick.** It read
  `[x]` for "macOS + Linux + Windows builds from CI" citing
  `.github/workflows/ci.yml` — a build that cannot have run. Now `[~]`,
  naming darwin as the only verified OS, with the reasoning left in
  `RELEASE_CHECKLIST.md` rather than restated. The rest of that line
  (normalized-hash library, bindings, per-game settings, the measured
  60.15 fps) is verified and stays.

  **New information this pass produced, and it is Brad's call:
  phases 2-6 have every ticket closed and NO recorded exit gate.** Only
  Phase 1 has one (2026-08-06). This is the 2026-08-05 finding —
  "R-05's phase gate is not enforced anywhere in code" — showing up as
  five phases of accumulated consequence. `ROADMAP.md` now marks the two
  facts **separately per phase** (*tickets closed*, proved by `plan.json`;
  *exit gate recorded*, proved by this ledger) rather than collapsing them
  into a ✅ that would manufacture verification nobody performed. The
  choice is retroactive gates or an R-05 amendment saying ticket
  completion is the exit; a docs edit cannot make it.

  **Board, re-derived rather than inherited:** `validate-plan` — 161
  tickets · 865 pts · **157 done / 4 blocked** · **claimable now: (none)**.
  The four are W7-08, W7-17, W7-18 (SPC700/S-DSP accuracy) and W11-06 (ten
  curated profiles); each waits on a ruling, none on effort.
  `validate-traceability` — 101/101 FR/NFR reachable, 33/33 stories
  covered, 9 decisions, zero dangling refs.

  Gate: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`,
  `cargo test --workspace`, `scripts/validate-arch.sh` (`arch OK`) all
  green, exit 0. **Workspace 1723 passing, 0 failed, 33 ignored** —
  measured, and identical to the count the W11-14 entry claims at this
  commit. `scripts/docs-gate.sh` green (this pass edits docs).

- **Ruling #4's premise tested and it HOLDS: a job ran on this machine
  today** (2026-08-31). The first Actions job to execute anywhere since
  ~2026-08-07.

  **The premise nobody had tested.** Ruling #4 (2026-08-26) rests on
  "GitHub does not bill self-hosted minutes on private repos". That is
  true of *minutes* — but the rejection this project has collected 166
  times reads *"The job was not started because an Actions budget is
  preventing further use"*, and **whether that gates job SCHEDULING or
  only BILLABLE scheduling decides whether the ruling is viable at all**.
  Nobody had checked, and porting ~200 lines of `ci.yml` to darwin before
  checking would have been the expensive way to find out.

  **The discriminator was free and it was unambiguous.** A ten-line
  `workflow_dispatch` probe (`runs-on: [self-hosted, macOS, ARM64]`, one
  `echo`, `timeout-minutes: 5`) went to **`queued`** and stayed there.
  Every hosted run fails in **4-5 seconds with zero steps executed** —
  including this repo's own CI and docs runs on the 2026-08-30 docs push,
  and the scheduled Nightly at 03:34 that same morning. Queued is not
  rejected. **The budget blocks billable runners, not the scheduler.**

  **Then it actually ran**, which is the half that `queued` does not
  prove: an ephemeral runner registered, took the job, and reported
  `success` in 4 seconds — `self-hosted scheduling works` and
  `Darwin ... 25.6.0 ... arm64` in the log. Registered, ran, deregistered;
  **no launchd service, nothing persistent installed**.

  **What this does NOT restore, stated before anyone infers otherwise.**
  A darwin runner recovers **one** of the three areas CI used to cover —
  the **cc65 deterministic fixture rebuild** (cc65 2.19 is already on this
  machine via brew). **Linux and the software-rasterizer GPU path
  (`LIBGL_ALWAYS_SOFTWARE=1` on llvmpipe) stay verified by nothing**, and
  `TESTING.md` §0 must keep saying so. §0's "neither is set up" is
  **unchanged by this entry** — a probe is not a gate, and yesterday's
  pass exists precisely because five documents claimed a mechanism ran
  when it did not.

  **Not a `runs-on` flip, and the port is not filed yet.** `ci.yml`'s
  `gate` job is Linux-shaped: `sudo apt-get install -y cc65`,
  `libasound2-dev`/`libudev-dev` in `build`, the llvmpipe path. The
  substitutions want enumerating up front rather than discovering one
  failed run at a time. **Law 8 is a design input here, not a footnote**:
  an auto-triggered `cargo test --workspace` runs unattended on the
  workstation an `interpolation.rs` loop panicked twice, so trigger scope
  (`push: [main]` only, no `pull_request`), an explicit
  `timeout-minutes`, and whether the heavy suites belong in an automated
  job at all are decisions the ticket must make rather than inherit.

  The probe workflow is **deleted in this same commit** — it existed to
  answer one question and it answered it.

- **W13-01 — the debugger's "daily-drivable" bar, written down** (2026-09-03,
  no code changed). VISION §5's only 18-month criterion with **no ticket, no
  test and no definition** now has all three.

  **The grading is `docs/design/DEBUGGER.md` §7.1** — every row of §§1-6
  against what ships, with the symbol that satisfies it named, because a
  grade with no citation is not a grade. **Met:** execution control
  including step-over/out/to-cursor (`StepMode`, JSR-only so a tail call
  cannot hang it), all five trace rings, the nestest-compatible NES trace
  formatter shared with the golden diff, lz4 trace-to-file, the whole NES
  viewer column, the Lua console, and §6's pay-for-use — which
  `benches/debugger_idle.rs` **measures** rather than asserts. **Seven
  gaps**, each cited.

  **The bar is §7.2, and B-0 is the whole thing in one sentence:** a ROM
  hacker, using only the running app, can find an unknown quantity in RAM,
  label it, promote the label to an annotation with a citation, export a
  profile skeleton and load it back — **on either console**. B-1..B-10
  decompose that into pass/fail parts. Nothing in the bar asks for a
  feature §§1-6 do not already promise: it is a conformance bar plus the
  reachability standard W10/W11 established, since a capability only tests
  can reach is not a capability a user has.

  **Two findings that would justify the ticket on their own.**
  (1) **`SnesCore::state_view()` returns empty slices** for `cpu_regs`,
  `vram`, `cgram`, `oam`, `ppu_regs` and `mapper_state` — only `wram` is
  real — and `stepper.rs` answers `None` for `bus()`/`cpu()` on
  `Machine::Snes`. The entire SNES viewer column is therefore
  **unbuildable**, not merely unbuilt: a panel written today would have no
  data source. This is precisely the half-console shape W11-10's close note
  predicted, arriving on the debugger side — the trait was adopted and one
  implementation of it is a stub.
  (2) **The profile-authoring pipeline is a test fixture.**
  `AnnotationStore`, `datacrystal::parse_tsv` and
  `profile_export::export_skeleton` are called from `crates/retroforge/
  tests/**` and from **nowhere** in `crates/retroforge/src`. VISION §3
  sells "Debugger → annotation → profile export" as a differentiator
  against Mesen's tiles-only pack builder; a user cannot reach it.

  **Expansion: `W13-02a`..`W13-02g`, 32 points**, replacing
  `VISION_PLAN.md`'s `points: ?`. `W13-02a` (real `StateView` for SNES) is
  first because it unblocks three of the others. **Four are claimable
  immediately** — W13-02a/d/e/f — and they are the first claimable tickets
  the board has had since 2026-08-30, because the debugger needs neither a
  ROM nor a ruling.

  Board: `validate-plan` **170 tickets · 904 pts · 158 done / 4 blocked /
  7 todo**; W13: 8 tickets / 34 pts. `validate-traceability` 101/101
  reachable, 33/33 covered, zero dangling refs. Law-3 gate re-run and
  **measured, not inherited**: exit 0, **1723 passing, 0 failed, 33
  ignored** across 124 suites — identical to the 2026-08-30 count, which is
  what a no-code ticket should produce. `scripts/docs-gate.sh` green.
  No code written (criterion 4).

- **W13-02f — the annotation → profile-export workflow reaches a user**
  (2026-09-04). VISION §3 sells "Debugger → annotation → profile export" as
  the differentiator against Mesen's tiles-only pack builder. Until today
  that pipeline was a **test fixture**: `AnnotationStore`,
  `datacrystal::parse_tsv` and `profile_export::export_skeleton` were called
  from `crates/retroforge/tests/**` and from nowhere in `src`.

  **The panel** (`DebugTab::Annotations`) creates, edits and deletes
  annotations, imports a DataCrystal TSV with its refusals **counted rather
  than silent**, and exports a skeleton **into the W9-02 profile editor**
  rather than to a file — GAME_PROFILES.md §3 hands step 2 to step 3, not
  to a directory, and a second save path would be a second thing to keep
  correct. The export appends the `[[identity]]` that `export_skeleton`
  cannot know, without which the profile could never match the game it came
  from.

  **Persistence** is `<config>/retroforge/annotations/<hash>.rfannot`,
  mirroring `game_settings`' one-file-per-hash shape. Two decisions worth
  recording. **The stored format is the interchange format** — DEBUGGER.md
  §4 offers SQLite or RON for storage and names JSON for exchange; using
  JSON for both means "export" is the file and "import" is dropping someone
  else's beside yours, instead of two representations to keep in sync. And
  **unlike `game_settings`, a corrupt file reports instead of falling back
  to empty**: an unreadable setting must not stop you playing, but showing
  an empty list to someone whose labels failed to parse invites them to
  re-label everything and save over it. Import runs through
  `AnnotationStore::add`, never straight through `Deserialize`, because
  FR-DBG-005's required `source` lives in `add` and not in the type.

  **A SECOND REACHABILITY WALL, found on the way, and it is the finding
  worth keeping.** *A tab that is in `DebugTab` but in no layout cannot be
  opened at all.* `restore_layout` only ever shows what the persisted file
  (or `default_layout`) names, and nothing could add one. **`LuaConsole`
  (DEBUGGER.md §5, shipped by W4-04) and `OamDiff` (FR-DBG-006, shipped by
  W4-06c) were both in that state** — working UI nobody could reach. An
  "Add panel" picker over `DebugTab::ALL` now opens any of them.

  It belongs in this ticket rather than a follow-up because the same wall
  applies to `Annotations`: putting it in `default_layout` alone would
  reach a fresh install **and nobody else**. Compounding it, the dock
  persists to `std::env::temp_dir()/retroforge-debug-dock-layout.toml` — a
  machine-**global** path, not the config root — so it is shared across
  sessions and `RETROFORGE_CONFIG_DIR` does not isolate it. **That was
  measured, not guessed:** the end-to-end test asserted the default layout
  and failed on this machine's stale file, which is how the wall surfaced.

  **W10-04's guard fired on this ticket's own code**, which is the
  discipline working rather than a nuisance: `surfaces_can_scroll` named
  all four new `*_ui` functions. `annotations_ui` gained a `ScrollArea`;
  the other three are in `BOUNDED` with the reason their content cannot
  exceed the container.

  Evidence: `tests/annotations_reach_the_app.rs` drives `RetroForgeApp`
  through the whole B-0 walkthrough — label an address through the panel's
  own form parse, import a table, save through the app's request path,
  export, then reopen the app and find the labels still there — and feeds
  the skeleton to `rf_profiles::load_str`, the **real** validator, because
  an export test that only checks the TOML parses proves nothing (W4-06b's
  vacuity trap). Plus 4 new `rf-debugger` annotation tests (JSON round
  trip, edit/delete with a stale index, the doc's own labelling example,
  and law-8 termination for the operand scanner), 3 persistence tests and 1
  layout test.

  `serde_json` becomes a direct dependency of `rf-debugger`, recorded in
  `TECH_STACK.md` §2; it was already in `Cargo.lock` at 1.0.151, and
  `cargo deny check licenses` reports the same single pre-existing
  rejection (`libfuzzer-sys`, NCSA) before and after.

  Bars closed: **B-6**, **B-7**, and the trace half of **B-8**.
  `DEBUGGER.md` §7.1's four §4 rows updated accordingly — the write_scope
  widening for that one file is recorded as a HANDOFF note on the ticket.
  Gate: **1733 passing, 0 failed, 33 ignored** (up from 1723), exit 0,
  `arch OK`; `validate-plan` 170 tickets · 904 pts.

- **W13-02e — real watchpoints, and one action promotes one to an
  annotation** (2026-09-04). `Condition::MemoryEquals` tested what memory
  *held* at an instruction boundary; a watchpoint tests what the machine
  *did*, at the cycle it did it. Only the bus can see that, so the
  evaluation lives in the core and the hit comes back as
  **`CoreEvent::MemWatch` — a variant that has been in the contract since
  W4-00/W4-01 with no producer.** This ticket is its producer.

  **No trait change was needed**, which is worth recording because it was
  the expected cost. `WatchTable` is a fixed-capacity value type, so
  `CoreConfig` stays `Copy` and `core.config().watches.set(..)` is the
  whole installation path — no new `EmulatorCore` method, and the two test
  mocks did not have to change. `MAX_WATCHES` is 8 with its reason stated
  rather than left as a magic number, and `WatchTable::set` **reports**
  refusals: a watch someone believes is armed and is not looks exactly like
  the game never touching the address.

  **Where the hooks went, and why.** CPU space **wraps**
  `read_untimed`/`write_untimed` rather than editing their bodies — the
  read has a dozen return points across its address decode, and a watch
  that fired on eleven of them would be the silent miss this design
  refuses. The DMC-DMA no-op re-reads go through the same wrapper
  deliberately: they are real bus reads with real side effects, which is
  the entire content of `dmc_dma_during_read4`. PPU space hooks
  `Ppu::mem_read`/`mem_write`, beside `observe_ppu_bus_address`, already
  the one place every real PPU-bus access passes through. A write is
  reported **before** it lands so the condition tests the value arriving; a
  read **after**, so it tests the value the machine got.

  **Promotion fills the form rather than storing.** DEBUGGER.md §1's click
  gives "address, size, label" — and only the first two are things a watch
  knows. The `source` FR-DBG-005 requires is a human's to write, and
  inventing one would be the exact provenance failure CONSTRAINTS §2
  exists to prevent. A PPU-space watch refuses: a profile's `[[memory_map]]`
  is CPU-bus addressed, so it has no row to become.

  **Watches are excluded from save state by name**, in `ppu/state.rs`'s
  exhaustive destructure, the same treatment `event_mask` and
  `accuracy_mode` already get — restoring them would carry whoever saved
  the state's watchpoints into your session.

  **A semantic bug the end-to-end test found, and the fix is a real
  behaviour change.** `sync_event_subscription` gated the whole
  subscription on `debug_panels.visible`, so **closing the debug window
  silently stopped an armed watch counting**. That is §6's rule for the
  event *viewer* and it is right for a viewer; a watch is armed until it is
  disarmed, and one that quietly stopped would read as "the game never
  touches this address" — the worst answer a debugger can give. Now the
  viewer needs `visible` and watches do not, with pay-for-use intact
  because nothing armed means no subscription.

  **SNES is not covered, and the reason is bigger than this ticket.**
  `grep -rn CoreEvent crates/rf-snes/src` returns **zero lines**: the SNES
  core emits no `CoreEvent` of any kind, so there is no channel for a hit
  to come back on. Installation is already core-agnostic (it goes through
  `CoreConfig`, which is on the trait), so a SNES session installs watches
  through the identical call today and simply gets no reports. Filed as
  **W13-02h** — the event-side sibling of W13-02a's state-side gap, and
  independent of it. Every `CoreEvent` consumer is NES-only until it lands:
  the event timeline, scroll telemetry, and these watchpoints.

  Criterion 3 **measured, not asserted**: `debugger_idle_cost` reports
  compiled-out **1.144 ms/frame** vs idle **1.122 ms/frame** — 0.981×
  against a 1.05× budget. Law 4 is checked by the mode-invariant suites
  rather than by inspection, and they are green.

  Evidence: `tests/watchpoints_reach_the_app.rs` arms a read watch on
  `$2002` (PPUSTATUS — every NES program polls it in its vblank wait, so a
  hit is guaranteed without the test knowing the fixture's RAM map, and a
  failure cannot be ambiguous between "watchpoints are broken" and "the
  game does not touch that byte"), runs 20 frames, asserts hits, then
  promotes and disarms. Plus 5 `WatchTable` unit tests, 2 breakpoint-engine
  tests and 1 promotion test. Gate: **1741 passing, 0 failed, 33 ignored**
  (up from 1733), exit 0, `arch OK`; `validate-plan` 171 tickets · 909 pts;
  docs-gate green.

- **W13-02d — the memory view is an editor, not a dump** (2026-09-04).
  `memory_view` was `build_rows` + `byte_at` and nothing else; the "find"
  box in `debug_dock` was the *trace* filter. Now: goto accepts `$`, `0x`
  or bare hex, because a ROM hacker types all three and none is wrong;
  find takes hex bytes spaced or run together and searches the rows **as
  one contiguous run**, so a match straddling a row boundary is found —
  a byte sequence does not care where the dump happens to wrap — walking
  matches on repeated presses and wrapping rather than silently stopping
  at the end. Annotated ranges are tinted and carry their label on hover,
  from the same `ram_labels` lookup the trace panel uses.

  **Live edit is gated on pause, and that is a correctness rule.** A poke
  sent while the machine runs lands at whatever cycle the command queue
  happens to drain on, so the same edit produces a different machine every
  time — and determinism is what this project rests on. Two guards for one
  rule, because this one writes to a live machine: the panel hides the
  editor when running, and `pump_memory_poke` refuses and **says so**
  rather than queueing. A byte that does not parse cancels rather than
  writing: putting "whatever parsed" into live memory is not a recoverable
  mistake, and neither is writing zero.

  **The trait-level `poke` W11-10 asked for is deliberately still not
  added**, and that is the decision rather than an oversight.
  `EmuStepper::poke_bus` already routes through `rf_nes::CpuBus::write` —
  the write a real instruction uses, so `$2001` genuinely toggles
  rendering. Promoting it to `EmulatorCore` would be speculative today: the
  memory panel is NES-shaped and there is no second core that can *display*
  memory to need a generic write. It belongs with W13-02b.

  Evidence: `tests/memory_editor_writes_the_machine.rs` asserts a running
  core **refuses** the write and says so, then pauses, commits the same
  edit, steps one scanline (a paused core sends no frames, so that is how
  the panel's snapshot refreshes at all) and finds the byte in the machine.
  Plus 3 `memory_view` unit tests. Gate: **1745 passing, 0 failed, 33
  ignored** (up from 1741), exit 0, `arch OK`.

  **Phase 13's debugger arc now stands at three of seven closed** —
  W13-02d, W13-02e, W13-02f, which is bars B-3 through B-8. What is left is
  the SNES half: `W13-02a` (state), `W13-02h` (events), and `W13-02b`/`c`
  behind them, plus `W13-02g`.

- **W13-02h — the SNES core now emits `CoreEvent`s; before today it emitted
  none** (2026-09-04). `grep -rn CoreEvent crates/rf-snes/src` returned
  **zero lines**: FR-CORE-006's whole subscription channel — the one the
  enhancement runtime, the event timeline and W13-02e's watchpoints all
  ride on — had no producer on SNES, so every consumer was NES-only
  whatever its own code said.

  **The design decision the ticket was filed to make** — where the queue
  lives — resolved to the **bus, not the PPU**. rf-nes queues on its PPU
  because that is where its frame boundary, its event mask and its scanline
  counter all are; on the SNES they are not in one place (the frame clock
  is `timing::Timing` on the bus, watch hits come from `SnesBus`'s own
  `read`/`write`, and the PPU knows about neither). The bus is the one
  owner that can see all of them.

  Each emission sits where the machine already knew: `FrameEnd` then
  `FrameStart` at `Events::frame_started`, in the order both variants' docs
  specify; `VblankStart` at `Events::vblank_started` and **whether or not
  the ROM enabled NMI**, because a subscriber is watching the machine, not
  the program's interrupt configuration; one `Scanline` per visible line
  crossed; `MemWatch` from the bus's own accessors — after a read, so the
  condition tests what the CPU got (register side effects included), and
  before a write, so it tests the value arriving.

  **`CoreConfig` is now a real path on this core**, which it was not:
  `SnesCore::step` pushes `event_mask` and `watches` on entry, so there is
  one place the bus can disagree with the config. The remaining asymmetry
  is recorded rather than quietly unified: rf-nes's mask lives on its `Ppu`
  and is *not* read from `CoreConfig`, so `EmuStepper::set_event_mask`
  still sets both.

  Evidence: 4 tests in `rf-snes/tests/snes_emits_core_events.rs` — an
  unsubscribed core emits **nothing**; a subscribed one reports the frame
  boundary, vblank and >100 scanlines per frame with `FrameEnd` before
  `FrameStart`; a watchpoint installed through `CoreConfig` reports hits
  and stops when cleared; and **subscribing does not change what the
  machine does**, compared by WRAM after three frames — a core whose
  debugger changed the game would be worse than one with no debugger. Plus
  an app-level test that a running SNES session actually feeds the event
  timeline. The test image is a 32 KiB LoROM built in the test rather than
  a fixture: these events come from the frame clock, which advances
  whatever the CPU is doing, so a fixture would only make the test depend
  on something else being right.

  Gate: **1750 passing, 0 failed, 33 ignored** (up from 1745), exit 0,
  `arch OK`; no SNES golden, vector or save-state test re-baselined.
  **Phase 13's debugger arc: four of eight closed** (d, e, f, h). What
  remains is `W13-02a` (SNES `StateView`, waiting on **D-6**) and
  `W13-02b`/`c`/`g` behind it.

## Brad's four rulings (2026-09-04), and what changed

Asked for after `docs/work/VISION_PLAN.md` §1's decision sheet had sat
unanswered through two sessions of Phase 13 work, with every remaining
board item behind one of them.

**1. D-6 / SNES `StateView` — SPLIT, do not rule the contract yet.**
W13-02a asked for six `StateView` fields. **Five — `vram`, `cgram`, `oam`,
`ppu_regs`, `mapper_state` — are raw byte arrays with no design question at
all**, and W13-02b (the SNES viewer column, the largest remaining piece)
needs exactly those five and *not* `cpu_regs`. Only `cpu_regs` carries the
D-6 question, because `StateView::cpu_regs` is an untyped `&[u8]`: either
the trait grows typed registers or each core picks a layout the shell must
know. W13-02a is now the five memories and is **claimable**; **W13-02i**
carries `cpu_regs` and depends on W13-02b — deliberately, because deciding
a contract with one consumer is deciding against a guess. It also inherits
the question W13-02d deferred for the same reason (an out-of-band bus
write) and the third item W11-10's note listed (APU access).

**2. D-2 / ROMs — Brad supplies them.** `roms/` already exists and is
gitignored (ruling #2, 2026-08-26). Verification happens locally; only the
profile — facts plus citations — is ever committed. This is the critical
path: W11-06 and W13-03 both wait on it, and the whole v1-freeze chain
(W13-04/05/06) waits on them, because **freezing a format before real
games have pushed on it freezes it around our own six fixtures**.

**3. D-3 / `spc_mem_access_times.sfc` is NOT the oracle.** W7-18's
criterion "reports PASSED TESTS" is replaced by conformance to **Overload's
`spc700_inst_op.pdf`** — logic-analyzer traces of real hardware, the
strongest provenance this project has used, and exactly what NFR-011 asks
for. That criterion was already met and verified opcode by opcode (the
ROM's unknown-classification markers went 8 → 0). The reason is on the
ticket: the nesdev thread naming Overload's document also records **higan
and Overload disagreeing** on `(dp),Y` and the CALL/RET/RTI stack orders
with no arbiter as of 2017, and the ROM compares an internal checksum it
never prints an expectation for — so passing it might mean matching a bug,
and each further edit moves a number that says nothing. **W7-18 is done.**
The ROM is re-filed on W7-17 as a **known-red with its reason**, never
silently waived.

**A consequence this ruling does NOT cover, flagged rather than assumed:**
W7-17 is still not claimable, because it also depends on **W7-08**, which
remains `blocked` on the four blargg **S-DSP** ROMs. Those are a different
oracle with no recorded higan/Overload dispute, so the ruling does not
extend to them by implication. Whether anomie's 32-cycle schedule is the
closing standard there the way Overload's traces now are for W7-18 is its
own call.

**4. D-1 / the runner is a persistent LaunchAgent.** The workflow's law-8
exposure is already bounded — push-to-main only, a 60-minute cap,
cancel-in-progress, and the heavy suites split out to `workflow_dispatch`.
An on-demand runner is a ritual, not a gate: an unstarted one is a silently
skipped gate, which is the failure this whole arc exists to end.
**Registration is Brad's command** — the permission classifier blocks it,
correctly, and it must be non-ephemeral this time since a runner that
deregisters after one job defeats the point.

**Board after the rulings:** `validate-plan` — 172 tickets · 914 pts ·
**claimable now: W13-02a**. D-4 (R-05) and D-5 (does Phase 13 exist) were
not put to Brad this round: D-5 is answered in practice by two sessions of
Phase 13 work, and D-4 blocks only a docs ticket.

- **W13-02a — `SnesCore::state_view` stops returning empty slices**
  (2026-09-04). The unblocker: the SNES viewer column was not merely
  unbuilt but **unbuildable**, because a panel written that day would have
  had no data source. `W13-02b` and `W13-02g` are now claimable.

  All five memories are real — wram (128 KiB, already was), vram (64 KiB),
  cgram (512 B), oam (544 = 512 plus the high table) and ppu_regs.
  **Two buffers exist and each has a reason.** `cgram_bytes`: `StateView`
  lends `&[u8]` and the PPU stores CGRAM as `[u16; 256]`; a word array
  cannot be lent as bytes without `unsafe`, which this workspace forbids
  outright. It is little-endian — the order `$2122` writes them in — so a
  viewer reading a pair back sees what the ROM wrote. `ppu_regs`: the SNES
  PPU is *decoded* into typed fields rather than kept as a register array,
  so the file is **rebuilt from the live fields** rather than shadowed at
  write time. A shadow updated inside `write_register` would be a second
  copy that can silently disagree with what the renderer reads — the exact
  failure `SnesBus`'s own doc warns about for VRAM ("every game would draw
  a black screen with nothing obviously wrong anywhere"). Both refresh at
  the end of every step: ~570 bytes against a frame already carrying
  ~245 KB of pixels.

  **`ppu_regs` is indexed so `[n]` is `$21nn`**, covering `$2100-$213F`. A
  viewer asking for `$2105` reads index 5 rather than learning a private
  field order — the difference between "the register file" and "some
  struct dump".

  **Two fields are empty on purpose and a test asserts it**, so filling
  them later is deliberate rather than quiet. `cpu_regs` is W13-02i's
  (ruling D-6). `mapper_state` is the *correct* report for a plain
  LoROM/HiROM: no bank registers, no IRQ counter, and `StateView`'s own doc
  says "empty slice for mappers with no persistent state".

  Criterion 2 landed as **`EmuStepper::state_view`** rather than by
  teaching the existing accessors: `vram()`/`palette()`/`oam()` return
  `&[u8; 0x1000]` and friends, NES-sized *by type*, so 64 KiB of SNES VRAM
  can never come back through them.

  Evidence: 3 tests — one asserts a length per field; one **writes through
  the machine's own registers** (`$2121`/`$2122` for a CGRAM entry,
  `$2105` for the BG mode) and reads the values back out of the view,
  because a view with the right lengths and zero content would pass a
  length test and still be useless; and an app-level one proves the shell
  surfaces it on a real SNES fixture. Gate: **1753 passing, 0 failed, 33
  ignored** (up from 1750), exit 0, `arch OK`; the NES path unchanged.

- **W13-02b — the SNES viewer column** (2026-09-04). Bar **B-1**: CHR at
  2/4/8bpp per BG char-base, per-BG tilemaps with flip and priority, CGRAM
  256 with the colour-math state, 128-entry OAM with the 32-per-line
  occupancy, and VRAM/CGRAM/ARAM as memory spaces.

  **The real design question was where the decoders live, and the answer
  is `rf-snes`, not `rf-debugger`.** `rf-debugger` may not depend on a core
  (validate-arch rule 3), and its NES decoders get away with it because NES
  CHR is *just bytes* — two bitplanes eight bytes apart, no register state.
  SNES tile data is not: a pixel's value depends on the layer's bit depth
  (2/4/8, chosen by the BG mode) and the bitplane pairs are interleaved at
  +0/+8/+16/+24 words. `bg::fetch_pixel`'s own doc calls getting that wrong
  "the mistake that makes graphics come out with the right shapes in
  scrambled colours". A copy in `rf-debugger` would have been this crate's
  most easily mis-transcribed knowledge, free to drift from the renderer
  that draws the game. So `rf_snes::debug` holds it and **`bg::fetch_pixel`
  now delegates to it** — one implementation, two callers, and all 263
  rf-snes tests including every golden stayed green through that refactor,
  which is what says the shared version is the same version.

  **The capture is gated, for a measured reason.** SNES VRAM is 64 KiB and
  ARAM another 64, so cloning them every frame of every session would be
  ~7.7 MB/s of copying for panels that are usually closed.
  `SetSnesDebugCapture` is the switch, driven by whether a SNES-capable tab
  is docked *and* the window is open — the trade `SetLayerExtraction`
  already makes for its two 240 KB buffers.

  **Console-awareness is one field, not a second set of tabs.**
  `PanelData::snes` is `Some` on a SNES session and `None` otherwise, and
  each viewer picks its arm from that, so a user does not learn two panel
  layouts (criterion 3). Opening a NES ROM after a SNES one clears it, and
  a test asserts that direction specifically.

  **Four details that would have been wrong if guessed**, each pinned by a
  test: tilemap quadrants are **not contiguous** (a 64-wide map puts its
  right half at +0x400, a 64×64 map's bottom-left at +0x800 — a viewer
  ignoring it shows the same quadrant four times); CGRAM is BGR555 with
  **blue in the high bits**, scaled `*255/31` so full scale is 255 and not
  248; OAM's high table supplies X's ninth bit and the size select two bits
  per sprite, and **X is signed 9-bit**, so `0x110` means −240 — a decoder
  stopping at 512 bytes would put every sprite past x=255 on the wrong side
  of the screen; and index 0 is transparent on every SNES layer, so the CHR
  page draws it as backdrop rather than as palette entry 0.

  Evidence: 6 unit tests in `rf_snes::debug`, plus an app-level test that
  opens RF-Scroller-S with the debug window open and asserts every viewer's
  input exists, decodes, **and is not all zeroes** — a viewer fed 64 KiB of
  zeroes would pass a length check and draw a blank page. W10-04's scroll
  guard fired on two new surfaces; both are in `BOUNDED` with the reason
  their content cannot grow. Gate: **1760 passing, 0 failed, 33 ignored**
  (up from 1753), exit 0, `arch OK`.

  Mode 7, HDMA lanes and the DSP voice/BRR view are **W13-02c**, split at
  filing time because each is its own decoder with its own oracle.
  **Phase 13's debugger arc: six of nine closed**; `W13-02c`, `W13-02g` and
  `W13-02i` are claimable.

- **W13-02c — Mode 7, HDMA lanes, and the DSP voice/BRR view**
  (2026-09-04). This closes **the whole of DEBUGGER.md §3**.

  **The camera trapezoid uses the renderer's own projection.**
  `debug::mode7_project` is now the single implementation of the matrix
  multiply and `ppu::mode7::render_scanline` delegates to it, so the
  outline a viewer draws cannot disagree with the picture the renderer
  produced. Every Mode 7 golden stayed green through that refactor, which
  is what says it is the same math. Corners are wrapped into the playfield
  with `rem_euclid`, because a corner at −50 is reading 974 rather than
  sitting off the edge.

  **The HDMA lanes record what actually transferred**, not what `$420C`
  enabled — the difference between "armed" and "did something". Recorded
  unconditionally, and the measurement is the justification: 262 bytes and
  at most eight bit-ORs per line, against the ~245 KB frame the same loop
  already produces. Cleared where HDMA itself re-initialises, so the view
  is this frame rather than an accumulation. A frame with no transfers
  **says so in words** — a blank strip alone reads as a broken viewer.

  **A BRR block is nine bytes, not eight** — one header plus eight of
  packed nibbles — and a decoder assuming eight would drift a byte per
  block and turn a sample into noise within a few dozen. The nibbles are
  signed 4-bit, and filters 1-3 are **recursive**, which is why the preview
  decodes sequentially from the sample start: a random-access decoder would
  draw a different waveform than the DSP plays. Pitch is shown both raw and
  as a ratio, because `$1000` is 1.0 and "4096" means nothing to a
  musician.

  **Mode 7 shares the tilemap tab** rather than getting its own: Mode 7 has
  no tilemap in the `BGnSC` sense — its map *is* the playfield — so a
  separate tab would be one the NES always leaves empty. Which view shows
  follows the live BG mode, and when the mode is not 7 the matrix is still
  shown, labelled as not in use, because the registers are real whatever is
  running.

  Evidence: 4 more `rf_snes::debug` unit tests (the Mode 7 interleave, an
  identity matrix giving exactly the screen rectangle, a rotation giving
  corners that are **not** axis-aligned, and the nine-byte BRR block with
  its flags), plus an app-level test that the three views are fed on a real
  fixture — including that a BRR decode over whatever bytes are in real
  ARAM does not panic, because a debugger that crashes on uninitialised
  audio memory is worse than one that shows noise. W10-04's scroll guard
  fired on all three new surfaces; each is in `BOUNDED` with the reason its
  content cannot grow (eight channels, eight voices, a 1024-square
  playfield — all hardware constants). Gate: **1765 passing, 0 failed, 33
  ignored** (up from 1760), exit 0, `arch OK`.

  **Phase 13's debugger arc: seven of nine closed.** `W13-02g` (SNES trace)
  and `W13-02i` (the D-6 `cpu_regs` question) remain.

- **W13-02g — the SNES trace, in bsnes convention** (2026-09-04). A 65C816
  disassembler had to be written: none existed. All 256 opcodes with their
  addressing modes, transcribed from the W65C816S opcode matrix and
  cross-checked against fullsnes (NFR-011). **There are no illegal opcodes
  on this chip**, which is why there is no `illegal` flag here and
  `rf_nes::trace` has one.

  **Why it takes `P` and `e` and not just bytes.** On a 6502 `LDA #$12` is
  always two bytes; on a 65816 it is two or **three** by the `M` flag, and
  `LDX` by `X`. A width guess does not merely misprint an operand — it
  reports the wrong instruction *length*, and every following line starts
  mid-instruction. Emulation mode pins both widths to 8 whatever `P` holds,
  so `e` is a parameter too.

  **A latent hang was found and fixed, and it is the finding worth
  keeping.** `latch_and_advance_frame_traced` took **every** exit through
  `nes_bus()`, which is `None` on a SNES session: the deadline compared 0
  against a budget (always true) and the frame check compared 0 against
  `self.frames` (never true on a fresh stepper). **Both exits were dead and
  the loop ran forever.** It was pre-existing — nothing had traced a SNES
  session, so nothing reached it — and this ticket's test exposed it by
  hanging for 600 seconds. Per **law 8** the run was killed and the loop
  found *before* anything was re-run. Fixed with an instruction counter
  that advances on every path whatever the console, plus switching the
  frame check to `self.frames`, which comes from `StepResult::frame_complete`
  and is the one frame count both consoles have. Noted while there: the old
  check compared the NES bus's own counter against a `start` taken from
  `self.frames` — two different counters that were only ever equal by
  coincidence.

  **One of my own test assertions was wrong, informatively.** I asserted
  the flag string contains `M` or `m`. A 65816 **comes out of reset as a
  6502**, so the first traced line of any SNES session is an
  emulation-mode line, where bit 5 is unused and bit 4 is `B` rather than
  `X` — `format_flags` renders `nv-BdIzc` deliberately, because printing M
  and X there would describe registers the chip does not have in that mode.

  Evidence: 9 tests including the **golden line pinned byte for byte**
  (criterion 3), both m/x width directions, emulation-mode forcing,
  `SEP`/`REP` always being one operand byte however the widths stand, a
  branch target relative to the *next* instruction and staying in bank,
  long addressing printing six hex digits, block move printing **source**
  first though it **encodes** destination first (the classic block-move
  bug), and a completeness sweep over all 256 entries. Gate: **1775
  passing, 0 failed, 33 ignored** (up from 1765), exit 0, `arch OK`.

  **Phase 13's debugger arc: eight of nine closed.** Only `W13-02i` — the
  `cpu_regs` contract question from ruling D-6 — remains.

- **W12-01 — the local gate runs unattended on a self-hosted darwin
  runner** (2026-09-15). Runner `rf-darwin` registered from
  `~/actions-runner` and installed as a LaunchAgent (Brad's commands, per
  the ticket note: the classifier blocks persistence, correctly). The
  2026-08-31 registration had written its credentials into a session
  scratchpad that was later cleaned, which is why every run since showed
  `cancelled` with nothing to pick it up — the exact silent failure the
  ticket's runner-location note predicted, arriving by the credentials
  file instead of the plist.

  **The first three real runs were all red, and all three were right.**
  Run 1 (re-run of 06406f2): `validate-evidence` rejected
  `docs/evidence/local-gate.json` as stale — generated 2026-08-23 at
  892e9ea, and W13-02e touched rf-nes cpu/ppu/apu/system after it.
  Regenerating it was impossible because `scripts/local-gate.sh` had
  been un-passable end to end since the same day: the crate-wide
  `-p rf-snes -- --ignored` sweep died on `blargg_spc`, which is RED by
  design (W7-08/W7-17's open scope) — and blamed the 65816 vectors for
  it. **Brad's ruling (option 1 of three):** the sweep skips blargg, and
  the blargg step reports its verdict every run but no longer exits the
  gate; W7-08's close criterion is to put the hard fail back
  (26f2cb5). Evidence regenerated from a clean tree at 26f2cb5, 31/31
  effective (46f5a2c). Run 2 (46f5a2c): everything green through
  `cargo test --workspace` — then `cargo deny check licenses` rejected
  libfuzzer-sys ("(MIT OR Apache-2.0) AND NCSA") via image → ravif →
  rav1e. Red on main since W10-03 added `image = "0.25"` as a
  dev-dependency with default features; `cargo deny` is not one of law
  3's four commands, so nothing local had run it. Feature-trim, not
  exception: the dev-dependency is PNG-only like the normal one, 474
  lock lines gone (bb21d05, outside this ticket's write_scope and said
  so). **Run 3 (bb21d05): run 35012699193, every step successful,
  4m28s** — fmt, clippy, arch, board validators, evidence, all three
  cc65 fixture rebuilds, tests, licence gate.

  **Acceptance, against the ticket:** (1) a completed green run was
  read, not a workflow file; (2) cc65 from brew, all three deterministic
  fixture rebuilds ran and passed in that job; (3) push-to-main only,
  60-minute cap, and the heavy suites are `workflow_dispatch`-only by
  written decision (fd05d3c, now also TESTING.md §0); (4) TESTING.md §0
  updated only now, and says darwin-only: Linux and the
  software-rasterizer path remain verified by nothing. The ticket's
  staleness-check worry (shallow clone silently degrading) is answered
  by evidence rather than argument: run 1 *detected* staleness in the
  reused `_work`, so the history is there.

  **Two hidden gates are now automated that never were:** the evidence
  file's staleness and the licence graph. Local gate this close:
  workspace 1775 passing / 0 failed / 33 ignored, arch OK.

- **W13-02i — `StateView::cpu_regs` is typed, and the register readout
  reads both cores through it** (2026-09-15). The D-6 question, decided
  against the second consumer W13-02b built, as the ruling required.

  **The decision: an enum of typed register files, not a byte layout.**
  `rf_core_api::CpuRegs` is `None | Mos6502(Mos6502Regs) |
  Wdc65816(Wdc65816Regs)`, plain `Copy` values filled at `state_view()`
  time. The argument that settled it is in the module doc: a CPU's
  *register set* is not private — it is the ISA, on nesdev and in the
  W65C816S datasheet — and a debugger cannot show `A` without knowing
  there is an `A`. What IS private is how a core stores it, and that
  never crosses the trait. `e` travels beside `p` on the 65C816 because
  it is not a bit of `p` and changes what two of `p`'s bits mean; the
  `flags()` renderers know that (`NV1BDIZC` in emulation, `NVMXDIZC`
  native), with tests. `CpuRegs::pc()` is the one register every
  consumer can read blind (`pbr:pc` flattened on SNES).

  **Both cores fill it, both mocks implement it, nothing returns empty.**
  `NesCore` copies its six registers; `SnesCore` its ten, and its
  W13-02a test now asserts field-by-field equality with the live CPU
  instead of asserting emptiness. The rf-core-api mock serializes a
  `Mos6502Regs` (seven bytes, distinct non-zero values so a dropped or
  swapped field fails the round trip); the harness's scripted core
  answers `None`, which is the truth for a core with no CPU.

  **The panel: one path, no console branch.** `registers_ui` sits at the
  top of the Trace tab — where bsnes and Mesen both put it — and is the
  only debugger surface with no `snes.as_deref()` fork: it matches the
  enum. The value reaches it as a typed field on `FrameMsg`, boxed for
  the same `large_enum_variant` reason OAM is, through `EmuStepper::
  cpu_regs()`, which is `state_view().cpu_regs` and nothing else.
  `register_rows` is separated from drawing and tested for both CPUs
  and for `None`. W10-04's scroll lint caught the new surface at once
  and it is listed as bounded with the reason (a register file is a
  fixed set), which is the lint working as designed.

  **What this decides for the other two trait gaps**, as the ticket
  asked: the rule is *a trait expression is added when a second core has
  a consumer for it, and it is typed, never a byte layout.* The
  out-of-band bus write has one consumer on one console and stays
  shell-side; APU access has no consumer through the trait at all and
  stays with `rf_snes::debug` until a viewer wants both APUs through one
  path. `EmuStepper::Machine` remains a concrete enum for those two plus
  the NES-shaped viewers — one gap closed, not all.

  **Outside write_scope, stated:** one mechanical line in
  `rf-harness/tests/blargg_protocol.rs` (the scripted core's literal)
  and one `BOUNDED` entry in `retroforge/tests/surfaces_can_scroll.rs`,
  both forced by the contract change. **Not done:** `docs/design/
  DEBUGGER.md` §"StateView" still says `cpu_regs` stays empty by
  decision — `docs/design/**` is outside this scope; the Rust doc on
  `cpu_regs.rs` is the specification until a docs ticket updates it.

  Gate: workspace **1781 passing / 0 failed / 33 ignored** (up from
  1775), arch OK, evidence OK, licences OK, validate-plan and
  traceability OK. **Phase 13's debugger arc is closed: nine of nine.**

## 2026-09-15 — BOARD CHANGE: a real ROM library arrives, ruling D-009, three corrections, wave 14 opened

**Brad supplied `~/Games/Roms`** — 5041 No-Intro archives, outside the repo,
never committed (law 5 untouched). The project had run its own fixtures and
test ROMs and nothing else for its entire life. Everything below follows from
measuring that library rather than reasoning about it: three throwaway probes,
each deleted before any commit, because a test hardcoding a home directory is
a test that passes on one machine.

**The census, and the finding it produced.**

| console | archives | open today | would open |
|---|---|---|---|
| NES | 1281 | 1058 | 1058 |
| SNES | 1265 | **0** | **1119** |

The SNES column is a **bug, not a missing feature**, and it is one match arm:
`rom_open.rs`'s `rom_from_zip` sniffs every entry and collects `Nes`
candidates, but its `Ok(Cartridge::Snes { .. })` arm is **empty** — a SNES
entry is inspected, recognized, and dropped, after which the archive reports
the generic "contains no recognizable ROM". A **bare** `.sfc` opens fine on
the non-zip path, which is what makes it a bug rather than a decision. No test
covers a zipped SNES ROM; that is why it survived since W1-06. Separately, the
library scan never opens archives at all (`ROM_EXTENSIONS` is `[nes, sfc, smc,
fig]`), so pointing the app at that folder today finds **zero** games — while
the zip capability it needs already exists, hardened, in the file-open path.

**Coverage, ranked by games, which this board has never had before.** Every
NES refusal is an unsupported mapper: 11 → 54, 79 → 28, 206 → 17, 71 → 17,
5 (MMC5) → 10, 64 → 9, 118 → 7, long tail. Those first four are 116 games of
simple discrete bank-switching and became **W14-04**; MMC5 is 10 games and an
order of magnitude more work, so it was deliberately left out. SNES refusals
are 14 Super FX, 13 DSP (Super Mario Kart, Pilotwings), 12 S-DD1, 11 SA-1
(Super Mario RPG, Kirby Super Star), 8 Cx4-class, 6 ExHiROM — each weeks of
work, and FR-CORE-035 already defers enhancement chips, so **no SNES chip
ticket was filed**. The largest SNES bucket (53, "unrecognized map mode") was
**checked before it could be ranked as a chip**: 41 are betas/protos/unlicensed
and 9 more are pirate carts or tech demos, leaving exactly **two** released
titles (HAL's Hole in One Golf, Super Adventure Island). Junk headers on
unreleased dumps, not a header-parsing gap — the check cost one probe run and
would otherwise have put the biggest number at the top of a roadmap.

**Ruling D-009 (Brad, 2026-09-15): local-only verification counts as
evidence**, provided the profile records the normalized hash of the ROM it was
verified against. That unblocks **W11-06**, blocked since 2026-08-26 on
"permitted is not verifiable". It relaxes neither law 5, nor FR-PROF-003's
source citations, nor FR-PROF-006. Same class as D-3.

**Two further decisions Brad made on the report:** a library root carries a
console hint and an archive holding no NES/SNES image is skipped rather than
listed (the supplied folder also holds 2507 Game Boy/GBA/GBC/VB archives, and
"listed, not dropped" was written for a stray file); and the scan gets **both**
a background thread and a path+size+mtime cache, because threading alone still
re-reads 1.1 GB every launch and caching alone still blocks on the first scan.

**Three board corrections — the record was wrong, not the work.**

1. **W7-08** said it was blocked behind **W7-18**, which closed on 2026-08-27
   under ruling D-3. That sentence had been false for two and a half weeks.
   Corrected, **not cleared**: today's gate shows the four blargg SPC ROMs
   still not passing (`spc_dsp6` prints "Echo/basics Passed 01" — subtest 1 of
   many, the exact false-green shape that reopened this ticket — and
   `spc_timer` prints "Failed 02"). It stays blocked on an open question
   instead of on a closed ticket: **nobody has diagnosed** whether the
   remainder is S-DSP work or SPC700 timing work, and that diagnosis is its
   own session.
2. **W7-17** carried `depends_on: [W7-08, W7-18]` while its own 2026-09-04
   amendment says *"Its depends_on W7-18 is now satisfied, so this is
   claimable"*. The prose was amended and the field was not, so the validator
   reported **nothing claimable on the entire board**. Field corrected to
   match the recorded ruling; no new ruling made.
3. **W11-06** unblocked to `todo` by D-009. Its SNES half is **sequenced
   behind W14-01** and that is recorded as a note rather than a dependency,
   because P7 forbids a forward-wave dep and W14-01 is wave 14.

**Wave 14 opened, four tickets, 23 points:** W14-01 (zip on the scan path and
the SNES-in-zip fix), W14-02 (background scan + cache), W14-03 (a **bounded**
boot census — child process per ROM, wall-clock cap outside the emulation
loop, buckets are triage and never a pass, a written unattended decision
before the first run: law 8 is criterion 1, because finding hangs is close to
the point of the exercise), W14-04 (the four mappers above).

**Left unfiled, deliberately, and named so it is not lost:** ruling D-2 refers
to a v1-freeze chain **W13-03/04/05/06** that exists in no ticket anywhere —
filing four tickets with no spec would be inventing scope, so they are Brad's
to define. `docs/ROADMAP.md` also has no section for phases 12, 13 or 14 and
is stale from Phase 9 onward.

Board: **176 tickets · 937 pts · 169 done**. Claimable: W7-17, W11-06, W14-01,
W14-04. validate-plan OK, validate-traceability OK (101/101 FR/NFR, 33/33
stories, 10 decisions).

- **W14-01 — the library scan opens zipped ROMs, and a zipped SNES
  cartridge is not dropped** (2026-09-15). The supplied library went from
  **zero SNES games to 1119**.

  | root | archives | entries | recognized |
  |---|---|---|---|
  | `nes` | 1281 | 1281 | 1058 NES |
  | `snes` | 1265 | 1265 | 1119 SNES |
  | both, one root | 5041 | 2546 | **2177** (1058 + 1119) |

  Measured by `library::tests::the_real_library_scans_when_one_is_configured`,
  which takes its directory from **`RF_ROM_LIBRARY`** and skips cleanly when
  it is unset, the way the 65816 vector suite does. No path under a home
  directory is committed and no ROM bytes are (law 5, criterion 4).

  **The bug was one match arm.** `rom_from_zip`'s `Ok(Cartridge::Snes { .. })`
  arm was **empty** from W1-06: a SNES entry was read, sniffed, recognized,
  and then dropped, after which the archive reported the generic "contains
  no recognizable ROM". The **bare** path had accepted both consoles since
  W11-12, which is what made this a bug rather than a decision, and no test
  covered a zipped SNES ROM, which is why it survived. There is one now,
  and it fails against the pre-ticket code.

  **Identity is the cartridge, never the archive** (criterion 1). A bare
  and a zipped copy of one ROM produce two entries carrying **one**
  normalized hash — asserted, because that hash is what per-game settings,
  save states and profile matching all key on, and hashing the zip instead
  would have quietly minted a second game. **A first draft went further and
  FOLDED the two entries into one; that was removed.** It hides a file the
  user has on disk, it fires on any two identical dumps rather than just
  this case, and "keep the first" is a pick however deterministically it is
  made — the thing `rom_open` already refuses when an archive holds two
  ROMs. Whether the grid shows one card per hash is a UI question with an
  owner; the scan reports what is on disk.

  **Three consistency fixes the census forced.** (1) `is_refused_cartridge`
  generalises W2-16's iNES-magic check by **error kind** — `UnsupportedMapper`
  and `UnsupportedChip` are only produced once a header has been located, so
  the file *was* a cartridge — which is how a zipped Super FX title now names
  its reason instead of reading as junk. (2) It also reports an entry whose
  **name** declares a ROM extension, because a corrupt bare `.sfc` was listed
  as unrecognized while the same file zipped vanished silently: 18 SNES
  archives sat in that gap (1247 entries became 1265). (3) `RomOpenError::
  NotNesImage` is **deleted** — unconstructed since W11-12, and its `Display`
  still said "only NES ROMs are supported so far", which was simply false.

  **A soundness bug in `rf-cart` was found and is NOT fixed here.** Pointed
  at the real Game Boy folder, `Cartridge::load` reported **130 of 681**
  archives as recognized cartridges: a SNES header has no leading magic, just
  a checksum and a reset vector at a fixed offset, and arbitrary ROM data
  hits that often enough to matter. `rf-cart` is outside this write scope and
  the fix belongs at the identity function rather than at one caller, so it
  is filed as **W14-05**. What shipped here is a **denylist** at the scan and
  zip paths (`names_a_foreign_console`) for names that *declare* a console
  this build does not run — which is why the whole-folder scan reports 2546
  entries and not 4250. It is a mitigation at one call site and its doc
  comment says so: a foreign ROM named `.bin`, the file-open dialog,
  `core_thread::spawn` and profile matching are all still unprotected.

  **Console hint on a root** (criterion 3): `LibraryRoot` is
  `#[serde(untagged)]`, so a settings file written before this ticket — a
  plain array of path strings — still deserializes untouched, and a root that
  never sets a hint still round-trips as a plain string. It is settable in
  Settings → Paths, because a hint nobody can reach is the W2-13 trap. It
  **filters, it does not save the read**: a zip's console is only knowable by
  opening it, and making the second scan cheap is W14-02's cache.

  **Also stated:** the scan is still synchronous on the UI thread and takes
  ~17s in release for 2546 archives. That is W14-02 and was split out on
  purpose. Two edits outside `library.rs`/`rom_open.rs` were comment updates
  in `core_thread.rs` and `stepper.rs` that cited the deleted error variant;
  both are inside this ticket's write scope.

  Gate: workspace **1789 passing / 0 failed / 33 ignored**, arch OK, evidence
  OK, licences OK, validate-plan OK (177 tickets after W14-05 was filed),
  traceability OK.

- **W14-05 — `rf-cart` reports Ok for data that is not a cartridge**
  (2026-09-15). False identifications fell from **130 to 11**.

  | measured over | archives | mistaken for cartridges |
  |---|---|---|
  | Game Boy folder, before | 681 | **130** (19%) |
  | GB + GBC + GBA + VB, after | 2495 | **11** (0.44%) |

  **The cause.** A SNES header has **no magic number** — iNES starts
  `NES\x1A` and can simply be looked at; a SNES header is a checksum, a
  reset vector and some text at `$7FC0` or `$FFC0`, and deciding whether
  they mean anything is the whole of the identification. `score_candidate`
  awarded 2 points for an intact checksum and 1 each for a high reset
  vector and a matching map-mode nibble — and accepted **any score above
  zero**. A reset-vector high byte over `$80` is one byte value in two, so
  a single coincidence minted a cartridge. This is the identity function
  that per-game settings, save states, profile matching and the library
  grid all key on: a false `Ok` invents a game.

  **The fix is structural first, evidence second.** Two **necessary**
  conditions now gate a candidate before it is scored at all — an assigned
  country code (`$00-$14`, fullsnes) and a plausible revision (`<= $0F`) —
  fields every real header fills in and arbitrary data clears about once in
  200. On top of that a candidate must reach **two** points from: intact
  checksum/complement (2), reset vector into the upper bank (1), a majority
  of the 21-byte title printable (1), a plausible ROM-size exponent (1),
  and the map-mode nibble agreeing with the location (1).

  **One design was tried and rejected on evidence.** Making the map-mode
  nibble a *necessary* condition is the obvious strong rule and it is
  wrong: real dumps exist whose header sits at one location while its mode
  byte names the other, and **`WWF Super WrestleMania (USA)`** — a released
  commercial title — is one. Found by listing what the rule cost rather
  than by reasoning about it.

  **Two deviations from this ticket's own acceptance, stated rather than
  waived.** Criterion 1 asked for **zero** false positives on the Game Boy
  folder without a caller's denylist; the result is **4** there, 11 across
  all foreign folders. Criterion 2 asked that **no** cartridge that loads
  today be lost; **4 of 1119** SNES dumps were. Both have the same root:
  prototypes and beta dumps ship with blanked headers whose only remaining
  evidence is a reset vector and a map-mode nibble, which is exactly the
  amount of signal arbitrary data can also supply. **Any rule strict enough
  to reject every foreign ROM rejects those too.** The 4 lost are named and
  none is a released commercial game — they are pirate carts, betas and
  demos (Aladdin 2000 (Pirate), F-Zero (Beta), Porky Pig's Haunted Holiday
  (Beta), PowerFest 94 among the 27 titles that now take the scored-out
  path). **Whether 0.44% is the right stopping point is Brad's call**; the
  alternative is losing more real prototypes.

  **The ratchet, not an assertion of zero.**
  `crates/rf-cart/tests/foreign_false_positives.rs` measures the rate
  against a colon-separated `RF_FOREIGN_ROM_LIBRARY` and fails above 1%.
  It reads each named directory **without descending**, so a parent folder
  holding NES and SNES games cannot be pointed at by accident — a test that
  can be misconfigured into failing teaches people to ignore it. It skips
  cleanly when the variable is unset. `zip` joins rf-cart as a
  **dev-dependency** at the same version and features the other two crates
  pin.

  **FR-CORE-013 is preserved and slightly widened.** Because the structural
  gate rejects an ExHiROM or SA-1 header before scoring, "no plausible SNES
  header" would have replaced "unsupported chip: ExHiROM" for twelve real
  titles. A fallback now names the chip whenever nothing qualifies. The
  no-candidate arm also stopped reporting `Truncated` for a long file that
  simply has nothing header-shaped in it.

  Gate: workspace **1792 passing / 0 failed / 33 ignored**, arch OK,
  evidence OK, licences OK.

- **W14-02 — the library scan runs off the UI thread and is cached between
  launches** (2026-09-15). A second launch is **490x faster**.

  | scan of the real collection | time | entries |
  |---|---|---|
  | cold, nothing remembered | **19.54s** | 2545 |
  | warm, nothing changed on disk | **0.04s** | 2545 |

  Cache file: 1.1 MB for 5041 remembered files.

  **Off the UI thread.** `rescan_library` returns immediately and a worker
  does the reading; `poll_library_scan` adopts the result at the top of the
  frame, before anything draws. The previous library keeps showing while a
  rescan runs, because a grid that empties itself mid-refresh reads as
  "your games are gone". A scan already in flight is never joined by a
  second one — `library_home` asks for a scan whenever it has no library,
  which is every frame until one arrives, and a thread per frame over a
  6 GB collection is its own outage. A machine that cannot spawn a thread
  scans inline rather than showing nothing for ever.

  **The first scan says so.** An empty grid during a 20-second scan would
  render as "no ROMs found", which is a different fact — the one G-21
  forced this screen to keep straight — so a scan in flight with no
  library yet gets its own state with a spinner and a repaint request.

  **The cache is keyed on path, length and modification time**, the triple
  `make` has used for fifty years, never on path alone: a ROM replaced in
  place by a different dump of the same size still changes its mtime, and
  a test asserts each of the three is load-bearing. **It never gets a
  vote** — a missing, unreadable or malformed cache file reads as *no
  cache*, so the scan simply does its full job. A library that came back
  empty because a cache file lost a brace would be far worse than a slow
  start, and that case has a test too.

  **Refusals are remembered, not just successes.** Discovering that an
  archive holds no cartridge costs exactly the same decompression as a
  success, and in a collection holding other consoles' games that is the
  majority of the work: 5041 files remembered against 2545 listed.

  **The proof that the cache is used is `learned`, not a stopwatch.** It is
  set only where a file is actually opened, so `learned == false` on the
  second scan means every entry came from the cache. Asserting on elapsed
  time would have been the obvious thing and the wrong one: a fast machine
  hides a re-read and a loaded one makes a cached scan look slow.

  **Tests stay synchronous.** `set_library_roots_for_test` still scans
  inline, because a harness that renders one frame and asserts on the grid
  cannot wait for a worker, and a test that slept until a thread finished
  would be a flake generator.

  Gate: workspace **1798 passing / 0 failed / 33 ignored**, arch OK,
  evidence OK, licences OK.

- **W14-04 — four discrete NES mappers, chosen by what the real library
  actually needs** (2026-09-15). **1058 -> 1174** playable NES games, and
  the +116 is exactly what the census predicted.

  | mapper | games | example |
  |---|---|---|
  | 11 Color Dreams | 54 | Bible Adventures |
  | 79 NINA-03/06 | 28 | Dudes with Attitude |
  | 206 DxROM / Namco 118 | 17 | R.B.I. Baseball |
  | 71 Camerica / Codemasters | 17 | MiG 29 |

  **Chosen by measurement, which is new for this board.** Every one of the
  223 refusals in a 1281-archive census was bucketed by mapper number and
  the four largest were taken. MMC5 is next at 10 games and an order of
  magnitude more work, so it was deliberately left out rather than swept in
  for tidiness.

  **What each one is, in one line.** 11 is a single register at
  `$8000-$FFFF` carrying a 32 KiB PRG bank in two bits and an 8 KiB CHR
  bank in four. 71 is UxROM that listens only at `$C000-$FFFF`, plus Fire
  Hawk's BF9097 single-screen latch at `$9000`. 79 puts its register in
  **expansion space** (`$4100-$5FFF`, decoded `addr & $E100 == $4100`),
  which is why it implements `cpu_write_expansion` and why it has no bus
  conflicts. 206 is the MMC3 ancestor with none of the parts that make
  MMC3 delicate: no A12 inversion, no PRG mode bit, no IRQ, no mirroring
  register. Each is cited to nesdev in its module doc (NFR-011).

  **THE BUG WORTH KEEPING, and unit tests did not catch it.** There are
  **two** mapper gates in two crates: `rf_cart`'s `SUPPORTED_MAPPERS`
  decides whether a file is a cartridge at all — which is what the library
  scanner asks — and `rf_nes`'s `EMULATED_MAPPERS` decides whether a
  session can start. The first was updated and the second was not, so the
  library listed 116 newly-playable games and **every one of them refused
  to run**. All four mappers' own tests passed the whole time: they never
  went through either gate. Found by running four real commercial ROMs for
  60 frames each, which is the difference between "the header parses" and
  "the mapper works". A permanent test now loads a synthetic ROM for every
  id in `EMULATED_MAPPERS` through `NesRom::from_ines_bytes` — which passes
  through **both** gates — and builds a `NesBus` from it, so the two lists
  cannot drift apart again silently.

  **Verified on real hardware images, not only on fixtures:** Bible
  Adventures (11), MiG 29 (71), Dudes with Attitude (79) and R.B.I.
  Baseball (206) each completed **60/60 frames**. That run was a throwaway
  and is not committed — no ROM bytes, no home-directory path (law 5) —
  and making it permanent is W14-03's bounded census.

  FR-CORE-013 is untouched: an unsupported mapper still fails with a
  diagnostic naming the number, and mapper 79's name was added to the
  diagnostic table (71 and 206 were already there).

  Gate: workspace **1824 passing / 0 failed / 33 ignored**, arch OK,
  evidence OK, licences OK.

- **W14-03 — a bounded boot census over a real commercial library**
  (2026-09-15). **2546 commercial titles run, and the emulator met them
  all for the first time.**

  | library | titles | rendered something | uniform screen | refused | crashed | timed out |
  |---|---|---|---|---|---|---|
  | NES | 1281 | 1167 | 7 | 107 | **0** | **0** |
  | SNES | 1265 | 303 | 806 | 150 | **0** | **6** |

  NES took 983s, SNES 891s, release build.

  **Law 8 was criterion 1, not a footnote**, because running thousands of
  unknown programs on the developer's own workstation is the RF-L-09 shape
  at scale and *finding hangs is close to the point*. Three bounds, in the
  design rather than bolted on: **one child process per ROM**, so a hang or
  an abort costs one row and cannot take the harness with it; a
  **wall-clock cap enforced by the parent**, outside any emulation loop, so
  it holds however tightly a child spins; and **`RF_ROM_LIBRARY` required**
  plus `#[ignore]`, so no gate and no plain `cargo test` can start it. The
  written decision that it **never runs unattended** is in `docs/TESTING.md`
  §0, recorded before the first full run and not after.

  The child is **this same test binary re-executed** through
  `current_exe()`, which is why a census that spawns 2546 processes needed
  no new binary and no new dependency for the crate.

  **Nothing it reports is a pass**, and the buckets say so in the output
  itself. "It booted" is not "it is correct"; a headline count of boots
  would repeat exactly the mistake that reopened W7-08.

  **Two findings, both filed rather than fixed here.** The census is a
  measurement; folding its results in would have turned it into an
  open-ended accuracy ticket.

  1. **W14-06 — the SNES paints a flat colour for most commercial
     titles.** 806 of 1109 loadable SNES titles emitted scanlines whose
     every pixel carried one palette index. A 60-title re-run with a finer
     bucket found **zero** cases of "no video at all", which is what
     separates a dead renderer from one drawing nothing. The same harness,
     the same 600 frames, the same sink gave NES 7 of 1174 (0.6%) against
     roughly 76% here — an asymmetry that says systemic and SNES-side, not
     a scattering of per-game bugs.
  2. **W14-07 — two SNES titles hang.** Six archives hit the 30-second cap:
     Radical Psycho Machine Racing and Super Buster Bros., each across
     their revisions and betas. Reproducing across four separate releases
     of the same title is what makes it a bug rather than a bad dump. They
     are the only hangs in 2546 titles.

  **The NES zeros are worth stating plainly**: 1281 real commercial
  programs, none of which this emulator had ever seen, and not one crash
  or hang.

  Gate: workspace **1824 passing / 0 failed / 35 ignored**, arch OK,
  docs-gate OK.

- **W14-06 — the SNES renders a uniform screen for most commercial
  titles** (2026-09-15). **303 -> 860** titles render. One over-specific
  comparison.

  | SNES library, 1265 titles | before | after |
  |---|---|---|
  | rendered something | 303 | **860** |
  | rendered a uniform screen | 806 | 244 |
  | emitted no video at all | 0 | 0 |
  | refused | 150 | 150 |
  | crashed | 0 | 0 |
  | timed out | 6 | 11 |

  **The renderer was never broken, and criterion 1 forced finding that out
  before changing anything.** A commercial SNES title uploads its sound
  driver to the audio chip before it enables the screen. The upload is a
  byte-at-a-time handshake: the CPU writes data and a counter, the boot
  ROM echoes the counter back. To start a new block the CPU **jumps** the
  counter. `IplBoot` accepted a jump of exactly one and **ignored anything
  else**, so a game that jumped further sat in a two-instruction wait loop
  for ever with the PPU still in forced blank — which is precisely the
  uniform backdrop the census measured.

  **Traced, not reasoned about.** Super Mario World transferred **3646
  bytes** across blocks, acknowledged counter `$3D`, wrote the next
  block's address to ports 2-3 and a non-zero kind to port 1, then wrote
  **`$41`** — four past the acknowledgement. Neither arm matched, the
  handler returned `None`, and the game spun on `CMP $2140 / BNE` with
  `distinct_pc = 2` for the rest of the run.

  **The fix is what the hardware does: a MISMATCH ends a block, not a
  particular distance.** The boot ROM never checks how far the counter
  jumped; it checks that the value is not the one it expects.

  **And the half that explains why the narrow rule was written.** `poll`
  feeds the current port-0 value in on a timer, so the value just consumed
  arrives again and again until the CPU writes the next one. Treating that
  re-read as a mismatch ends every block after its first byte — it broke
  two existing tests within seconds of the first attempt. A re-read of the
  last acknowledged counter is now explicitly "nothing new", and both
  halves have their own regression test.

  **Not fixed, and now visible.** Super Mario World gets past the upload
  entirely — its ports go quiet, meaning the driver is running — and
  stalls somewhere else. The timeout bucket rose from 6 to 11 because
  hundreds of titles now reach code nothing had reached before; five new
  hangs are recorded on **W14-07** rather than swept into this close. A
  census bucket rising after a fix is the honest shape of progress.

  Gate: workspace **1826 passing / 0 failed / 35 ignored**, arch OK,
  licences OK.

- **W14-07 — two SNES titles hang the core** (2026-09-15). **They are not
  hung.** Closed on its second branch: the cause is named, with a
  profiler behind it, and the fix is filed as **W14-08**.

  | | frames | wall clock |
  |---|---|---|
  | Super Buster Bros. | 20 | **2.00s** |
  | Zelda: A Link to the Past | 20 | **0.03s** |

  Both cores are executing; neither is stopped, neither is stuck. Super
  Buster Bros. runs at **100ms per frame against 1.5ms** — 66x slow, so
  600 frames takes a minute and the census's 30-second cap kills it. "It
  stalls" was a conclusion, not an observation, which is RF-L-12's fourth
  rule and it applied again here.

  **Where the time goes, from `sample` and not from reading code.** 4587
  of 4609 samples are in `render_scanline_masked` ->
  `render_scanline_hires`, and inside `render_sub_scanline` the largest
  single leaf is **`<Ppu as Clone>::clone` at 957 samples**, essentially
  all of it in `memmove`.

  **The line is one line.** `render_sub_scanline` does
  `self.with_line_state(line).unwrap_or_else(|| self.clone())` — and
  `with_line_state` clones as well, so either branch is a **full `Ppu`
  copy per scanline**. A `Ppu` carries 64 KiB of VRAM plus CGRAM, OAM and
  two ~224-entry `Vec`-of-`Vec` fields, so one frame is roughly **14 MB of
  memmove and tens of thousands of allocations**.

  **The clone is not gratuitous, which is why this is a separate ticket
  and not a quick edit.** `render_scanline_live` takes `&mut self` and
  mutates sprite-limit flags; the forced-blank test exists to assert those
  do not accumulate. The shadow gives the sub screen its own copy of that
  mutable state, and any replacement has to keep that isolation. Rushing
  it into the most golden-protected code in the project at the end of a
  long session would be the wrong trade.

  **It is also not about two games.** Any title using a hires mode or the
  sub screen for colour math takes this path; the timed-out bucket is
  merely where it crosses a 30-second cap. Two earlier false starts are
  worth recording: the mid-line-write segmentation path was suspected and
  **measured to be zero** for both titles, and an earlier reading blamed
  the APU, which the profile shows is not on the path at all.

  Board: W14-08 filed with the profile, the line, and three named shapes
  the fix could take.

- **W14-08 — the sub-screen path clones the whole PPU once per scanline**
  (2026-09-16). **105 ms per frame -> 1.0 ms**, and no pixel moved.

  | title, release build, 60 frames | before | after |
  |---|---|---|
  | Super Buster Bros. | 105.1 ms/frame | **1.01** |
  | Radical Psycho Machine Racing | 103.4 | **0.94** |
  | Batman Forever | 226.9 | **2.54** |
  | Judge Dredd | 166.0 | **1.93** |
  | Zelda: A Link to the Past (the plain-title reference) | 0.86 | 0.88 |

  **The ticket's diagnosis was right and short by a factor of 256.** The
  profile named one full `Ppu` clone per sub scanline. Reading the path
  before touching it found that `render_sub_scanline` also asked
  `layer_at` for the main screen's layer at each dot — and `layer_at`
  cloned the PPU and composed the entire line again, **once per pixel**.
  So a hires or colour-math line was 257 clones and 257 full compositions,
  which is the ~3600 samples the profile put in `render_scanline_hires`
  beside the 957 it put in `clone`. Batman Forever and Judge Dredd, two of
  the five titles W14-06 pushed into the timed-out bucket, take this path
  too and are in the table for that reason.

  **The fix is save/restore, not a refcount.** Every fetcher takes `&Ppu`,
  so the memory never changes during a composition and a clone was only
  ever isolating the register file, two write-twice latches a replayed
  scroll write toggles, two flags a replayed `$2130`/`$2133` write sets,
  and the sprite-limit flags. `LineScratch` captures exactly those, the
  line is composed **in place**, and the scratch is put back. The main
  screen keeps its limit flags on restore, because `$213E` is sticky
  until vblank; the sub screen restores them too, because its sprite
  evaluation must never reach `$213E`. `with_line_state` became
  `apply_line_state`, and the main-screen layer line is composed once per
  sub scanline instead of once per dot.

  **Criterion 2 was checked on real games, not only on goldens.** A
  throwaway probe (deleted, never committed) hashed every emitted palette
  index over 60 frames of each title above; the hash is identical before
  and after for all five, including the three that render. The seventeen
  PPU goldens and every mode-7/window/colour-math test pass unchanged.

  **Criterion 3 has a test that bites.** 33 sprites on the sub screen and
  none on the main screen must leave `range_over` clear and TS must be
  swapped back out of TM. Removing the sub screen's flag restore makes it
  fail; that was run, not assumed.

  **What this does not close.** The Flintstones and Elite Soccer are in
  the same timed-out bucket and were 0.6 ms/frame before this change,
  emitting a uniform screen — they are a different thing, and it is on
  W14-07's list, not this ticket's.

  Gate: workspace **1827 passing / 0 failed / 35 ignored**, arch OK,
  local-gate exit 0 (blargg SPC red by design while W7-08/W7-17 are open), the six ignored SNES PPU golden tests (PeterLemon, undisbeliever, region) all pass.

- **W14-09 — the APU only ran while the CPU touched a port, and dropped
  every cycle past 64** (2026-09-16). **870 -> 934** SNES
  titles render something, re-measured over the same 1265 archives.

  | SNES library, 1265 titles | after W14-08 | after W14-09 |
  |---|---|---|
  | rendered something | 870 | **934** |
  | rendered a uniform screen | 245 | 181 |
  | refused | 150 | 150 |
  | crashed | 0 | **0** |
  | timed out | 0 | **0** |

  **Found by probing the uniform bucket, not by reading the scheduler.**
  Six titles instruction-stepped with a ring buffer of APU port changes
  fell into two shapes: ActRaiser, Final Fantasy III and Cool Spot had
  the 65816 polling `$2140` for `$BBAA` — the boot ROM's ready signature
  — while the SPC driver ran its N-SPC main loop normally; Cybernator,
  Illusion of Gaia and The Flintstones had the 65816 running freely and
  the SPC700 pinned at one address.

  **Traced on ActRaiser.** The CPU uploads a stub to `$0400`, starts it,
  waits two vblanks, writes `$FF` to port 0 and waits for `$BBAA`. The
  stub handles `$FF` at `$0601` by calling `$0F0C`, the only `MOVW
  $F4,YA` in the driver: it republishes `$AA`/`$BB` itself. But its init
  writes `$F1=$30` at `$042A`, clearing the incoming ports, and in the
  trace the CPU's `$FF` landed 1558 instructions BEFORE that write: two
  vblanks after being started the SPC700 was still at `$0407`, inside a
  240-iteration zero-page clear that costs about 2.3 ms on hardware.

  **The mechanism was `catch_up_apu`.** It was called only from the
  `$2140-$2143` arms, and it subtracted the whole debt and then ran at
  most 64 SPC cycles of it — everything past 64 was discarded. A game
  waiting on `$4210` or a RAM flag left its sound driver frozen; one
  polling a port fed it 64 cycles per read. The pinned-SPC shape is the
  same bug seen from the other side. `SnesSystem::step` also never
  charged DMA cycles to the APU, so every transfer froze it too.

  **The fix is per-instruction settlement with nothing forgiven.** The
  system step accrues the instruction's master cycles, DMA included, and
  settles the APU every instruction; the port arms still settle first so
  a read sees a state the APU reached. The bound is a sanity limit whose
  remainder carries. And overspend became an explicit balance: an SPC700
  instruction is atomic and costs 2-12 cycles, and the old saturating
  fold-back forgave the surplus — harmless in 64-cycle lumps, but once
  calls owed one cycle each it ran the SPC at one instruction per cycle.
  **The new ratio test measured that at 4.4x too fast before the balance
  existed**, which is the test earning its place rather than decorating
  the fix. `EMULATION_CORES.md` §1 asks for catch-up to the master cycle
  and forbids a free-running *thread*; it never asked for a schedule that
  only moved on port traffic.

  **What moved and what did not.** blargg's four SPC verdicts are
  byte-identical before and after; PeterLemon, undisbeliever and region
  goldens and the dsp6 phase probe all pass. The old handshake test
  asserted the SPC700 sat at `$0200` after hand-over — true only because
  it was starved — and now asserts it is executing from there. After the
  fix, ActRaiser runs its Mode 7 intro with the screen on, Final Fantasy
  III and Cool Spot enable every layer with VRAM populated, and
  Cybernator's SPC executes 627 distinct addresses instead of one.
  Illusion of Gaia moved to a different port wait and The Flintstones
  did not move; both are still in the bucket and are the next probe.

  Gate: workspace **1829 passing / 0 failed / 35 ignored**, clippy clean,
  arch OK, local-gate exit 0 (blargg SPC red by design while W7-08/W7-17 are open, verdicts byte-identical to before).

- **W14-10 — three boot-path defects, and a fourth behind them, found by
  tracing the uniform-screen bucket** (2026-09-16). **934 -> 1001** SNES
  titles render, same 1265 archives, same harness.

  | SNES library, 1265 titles | after W14-09 | after W14-10 |
  |---|---|---|
  | rendered something | 934 | **1001** |
  | rendered a uniform screen | 181 | 114 |
  | refused | 150 | 150 |
  | crashed | 0 | **0** |
  | timed out | 0 | **0** |

  **First, a null result worth having.** All 181 uniform-screen titles were
  re-run for 1800 frames instead of 600; exactly one (Knights of the Round,
  at frame 909) was merely slow. The bucket is defects, not patience.

  **1. `$4200` with H/V IRQ disabled now drops a latched TIMEUP flag.**
  Final Fantasy Mystic Quest sat halted at `$008254`, the second of three
  `STP` traps behind a routine that disables NMI and forces blank. A ring
  of the last 120 distinct PCs read `... 00B853 000117 00B821 00011B
  008253`; the native vectors put IRQ at `$0117`, a WRAM `JML $00B821`,
  and `$00:B821` is a `BRK` whose vector `$011B` is `JML $008253`. So an
  IRQ was taken right after a `PLP`, into a handler that means "an IRQ here
  is impossible" — and the routine had written `$4200 = 0` twenty bytes
  earlier. The bus wrote `nmitimen` and nothing else; `IrqTimer.fired`
  stayed latched and fired the moment I cleared. fullsnes `$4211`: the flag
  is reset on disabling IRQs via `$4200`; bsnes clears `irqLine` on the
  same write.

  **2. The H/V counter latch exists now.** With the IRQ gone, Mystic Quest
  looped in `$00:B836-B857`: `LDA $2137` / `LDA $213F` / `LDA $213D` /
  `LSR` / `BCS`, spinning until the latched line is even. None of `$2137`,
  `$213C`, `$213D`, `$213F` or `$4201` was mapped, so it read open bus for
  ever. `HvLatch` implements SLHV, the two counters with their read
  flip-flops, STAT78 (latch flag, PAL bit, PPU2 version, flip-flop reset)
  and the WRIO bit-7 falling edge, cited to fullsnes; `peek` toggles
  nothing. Mystic Quest now runs with the screen on, V-IRQ driving a
  raster chain that rewrites its own vector trampoline per phase — and
  still shows a uniform frame. That is a further defect, recorded on the
  ticket rather than smoothed over.

  **3. The boot hand-over no longer banks the IPL out.** Probing a third
  batch found the largest shape: Bust-A-Move, Pocky & Rocky, Super Bonk,
  Uniracers, Wild Guns, Yoshi's Cookie and the Rock N' Roll Racing betas
  all ended with the SPC700 stopped at `$00F5`-`$00F8`. A port-change
  ring on Wild Guns and Bust-A-Move showed why: the CPU finishes an
  upload, writes ports 2-3 = `$FFC0`, kind 0, and a counter — a commanded
  jump to the boot ROM's entry, to reboot the APU and upload the real
  driver. At that exact hand-over the HLE cleared `ipl_enabled` "so the
  uploaded program owns the whole address space". fullsnes `$F1` bit 7 is
  set at reset and only the program's own write clears it; the jump
  landed on zero-filled ARAM, the SPC700 NOP-slid into the port page,
  read the CPU's `$FF` as `STOP`, and the 65816 waited for `$AA`/`$BB` for
  ever. The test that asserted the bank-out now asserts the opposite.

  **4. And the one behind it: the boot ROM clears zero page before it
  publishes `$AA`/`$BB`.** With the window mapped, Super Bonk got further
  and stopped again — the CPU spinning on `CMP $2140` for `$E3`, the echo
  of its jump counter, while the port held `$AA`. Re-entry republished the
  signature on the very next SPC instruction. The real ROM (fullsnes,
  "SNES APU Boot ROM") clears `$00-$EF` first: 2404 cycles by the SPC700
  table, about 2.3 ms, during which the echo stays readable. A new
  `Initialising(cycles)` boot state counts that down one poll per SPC
  cycle and only then publishes; save state carries it. Super Bonk and
  the Rock N' Roll Racing beta render after this.

  **What moved and what did not.** blargg's four SPC verdicts are
  byte-identical throughout; PeterLemon, undisbeliever, region goldens and
  the dsp6 phase probe pass. Still in the bucket with a named cause:
  Blackthorne (its driver polls a voice's ENVX through `$F3` until it
  decays below 8 — S-DSP envelope work, which is W7-08 and blocked),
  Soul Blazer (a driver-side upload completes and then jumps into `00 FF`
  data at `$0306`), NHL 95 and The Flintstones (the 65816 executing WRAM
  garbage and an RTS loop respectively — CPU-core suspects), Illusion of
  Gaia and ActRaiser 2 (running a scripted APU sequence with long frame
  waits; not yet understood), Clay Fighter (the driver's ARAM clear takes
  seconds and then re-uploads; slow, cause open).

  Gate: workspace **1834 passing / 0 failed / 35 ignored**, clippy clean,
  arch OK, local-gate exit 0 (blargg SPC red by design while W7-08/W7-17 are open, verdicts byte-identical).

- **W14-11 — a per-title diagnostic probe for the census buckets**
  (2026-09-16). `crates/rf-harness/tests/title_probe.rs`, the tool that
  found W14-09 and W14-10, committed as an `#[ignore]`d env-driven test
  and named in TESTING.md §0 as the second step of the triage.

- **W14-12 — MMC1 SUROM, GxROM and TxSROM** (2026-09-16). NES census,
  same 1281 archives: **1167 -> 1180** render, uniform
  7 -> 6, refused 107 -> 95, crashed
  **0**, timed out **0**.

  **Chosen from the per-title census plus an iNES-header tally**, which
  the board had not had for NES since W14-04: mapper 5 (MMC5) 11 titles,
  64 (RAMBO-1) 9, 118 (TxSROM) 7, 66 (GxROM) 5, 9 (MMC2) 4, 69 (FME-7)
  4, 119 (TQROM) 3, long tail. Of the seven uniform-screen titles only
  two were retail — Dragon Warrior III and IV — and both are 512 KiB
  MMC1 boards whose upper PRG half comes from CHR bank 0 bit 4 (nesdev
  MMC1, SUROM), which `mmc1.rs` had documented as unmodelled since
  W2-02. The other five are a proto, two bad dumps, a test program and
  a compilation cart.

  **TxSROM needed a mirroring the enum could not spell.** CIRAM A10 is
  wired to CHR bank bit 7, per the register mapping each table's
  A10-A12 (nesdev INES Mapper 118), so `[1, 1, 0, 0]` and mixed pages are
  reachable. `rf_cart::Mirroring::PerTable([u8; 4])` was added, the PPU
  resolves it per table, and the save state appends discriminant 5 with
  the page bits in the high nibble rather than renumbering.

  **Left out on purpose, and said so:** TQROM mixes CHR RAM banks into
  the CHR window, which this crate's push/materialize CHR design cannot
  round-trip (mappers/mod.rs doc), so it would boot with broken
  graphics; MMC2 needs a PPU tile-fetch hook the Mapper trait lacks;
  RAMBO-1 needs its own IRQ model. Each is its own ticket.

  Gate: workspace **1840 passing / 0 failed / 36 ignored**, clippy clean,
  arch OK, local-gate exit 0. The six titles still uniform are a proto, two bad dumps, a test program, a Buzz & Waldog proto and a compilation cart: no retail NES title in the library renders a uniform screen.

- **W14-13 — MMC2, a CHR latch the PPU switches at the fetch**
  (2026-09-17). NES census, same 1281 archives: **1180 -> 1184** render,
  refused 95 -> 91, uniform 6, crashed **0**, timed out **0**.

  **The mapper cannot be the one that switches.** MMC2's latches flip
  when the PPU *fetches* tile `$FD` or `$FE` (nesdev MMC2: `$0FD8`/`$0FE8`
  for the left half, `$1FD8-$1FDF`/`$1FE8-$1FEF` for the right), between
  two tile fetches mid-scanline. This crate's mappers push a materialised
  CHR window after CPU writes — instruction granularity, one to two tile
  fetches late — so the tiles after every `$FD`/`$FE` tile would come from
  the wrong bank. The PPU owns it instead: `Mapper::chr_latch` hands it
  four 4 KiB banks plus the selection, `mem_read` flips the selection
  right after the triggering read, and the bus copies the selection back
  each instruction (`note_chr_latch`) so a save state carries it. The
  unit test reads a trigger address and asserts the very next pattern
  read is from the other bank.

  **A latent gap closed on the way.** A mapper state load never re-pushed
  the restored bank registers into the PPU; every banked CHR-ROM mapper
  resumed a state with the window it had before the load. The load arm
  now re-pushes window, latch and mirroring.

  All three Punch-Out!! archives exit the census child in the rendered
  bucket. Left in the refused bucket, each its own ticket: MMC5 (11),
  RAMBO-1 (9), FME-7 (4), TQROM (3, blocked by the CHR push design),
  multicart and unlicensed long tail.

  Gate: workspace **1844 passing / 0 failed / 36 ignored**, clippy clean,
  arch OK, local-gate exit 0.

- **W14-14 — FME-7 and RAMBO-1 on one CPU-cycle tick** (2026-09-17).
  NES census, same 1281 archives: **1184 -> 1197** render, refused
  91 -> 78, uniform 6, crashed **0**, timed out **0**.

  **One hook, two boards.** Both count CPU cycles for their IRQ, and
  nothing on the Mapper trait could see a CPU cycle: MMC3 is clocked by
  PPU A12 edges the bus pulls from the PPU. `Mapper::tick_cpu_cycles` is
  driven from `tick_master`, the single place the bus advances its
  master clock, so DMA-stolen cycles count too, and a rising IRQ queues
  the same `MapperIrq` event the A12 path does.

  **FME-7** (nesdev): command at `$8000`, parameter at `$A000`; eight
  1 KiB CHR banks, three 8 KiB PRG windows with `$E000` fixed, four
  mirroring modes, a 16-bit counter that decrements every CPU cycle and
  raises the IRQ on the `$0000 -> $FFFF` wrap when enabled. **RAMBO-1**
  (nesdev): MMC3's register file plus R8/R9 for 1 KiB CHR mode, R15 as a
  third PRG window, the P bit rotating the three PRG registers, and a
  second IRQ clock at one per four CPU cycles chosen by `$C001` bit 0.

  **Not modelled, written down:** FME-7's `$6000-$7FFF` ROM banking (no
  `$6000` hook on the trait) and 5B audio; RAMBO-1's one-clock IRQ delay
  quirk. All seven retail titles render. Left in the NES refused bucket:
  MMC5 (11), TQROM (3), and a multicart/unlicensed long tail.

  Gate: workspace **1850 passing / 0 failed / 36 ignored**, clippy clean,
  arch OK, local-gate exit 0.

- **W14-15 — five small boards: BNROM/NINA-001, Camerica Quattro,
  Sachen, Death Race, Jaleco JF** (2026-09-17). NES census, same 1281
  archives: **1197 -> 1212** render, refused 78 -> 63, uniform 6,
  crashed **0**, timed out **0**.

  The tail of the refused bucket, taken by what has retail or widely
  played titles behind it: Deadly Towers and Impossible Mission II (34),
  the three Quattro carts (232), Tengen Tetris and Panesian's three
  (148), Death Race (144), the Ninja JaJaMaru retro-collection dumps
  (87). Two of the boards keep their registers in `$6000-$7FFF`, so the
  Mapper trait gained `cpu_write_wram`, an observer the bus calls after
  storing the byte in PRG RAM, and the CHR/latch/mirroring push after a
  write became one helper shared by the `$6000` and `$8000` arms.

  Mapper 34 is two boards under one number; nesdev's rule without NES 2.0
  is used: CHR ROM means NINA-001, CHR RAM means BNROM. Death Race is
  Color Dreams with bit 0 forced from the ROM byte under the write, and
  its test writes a value the ROM overrides both ways. Left in the NES
  refused bucket now: MMC5 (11), TQROM (3), and multicarts, Racermate
  and CPROM that stay out on purpose.

  Gate: workspace **1856 passing / 0 failed / 36 ignored**, clippy clean,
  arch OK, local-gate exit 0.

- **W14-16 — MMC5 slice 1** (2026-09-17). NES census, same 1281
  archives: **1212 -> 1222** render, refused 63 -> 53, uniform 6,
  crashed **0**, timed out **0**. Castlevania III boots.

  **Four PPU seams instead of one more mapper file.** The crate's mappers
  push a materialised CHR window and a `Mirroring` into the PPU, and
  MMC5 needs the PPU to do four things no other board does: read two
  nametables from memory only the cartridge has — its 1 KiB extended
  RAM, or a constant fill tile (`PerTable` kinds 2 and 3, routed in
  `ppu/mem.rs` before the CIRAM offset, CPU-reachable through the bus at
  `$5C00`); fetch 8x16 sprite patterns from a different bank set than the
  background (a second window used only at the sprite pattern fetch,
  with the mapper snooping PPUCTRL for the size); count rendered
  scanlines for its IRQ (a dot-0 signal drained like the A12 edges); and
  answer CPU reads in `$5000-$5FFF`. Every seam is `None` or zero for
  every other board, and the goldens say the fetch paths did not move.

  **Registers as nesdev gives them:** PRG modes 0-3 with `$5117` always
  ROM, CHR modes 0-3 for both bank sets with `$5130`'s high bits,
  nametable mapping, fill tile and attribute, the scanline counter with
  the in-frame flag and `$5204` acknowledging on read, the multiplier.
  **Not in this slice, written down:** extended attributes (`$5104` mode
  1) and the vertical split change the background fetch itself and are
  slice 2; RAM mapped into `$8000-$DFFF` has no trait path to the bus's
  PRG RAM and reads as open bus (none of the library's titles does it).

  The two "unsupported mapper" tests had chosen MMC5 as their durable
  example; both now use MMC4, and the one in `rom_open.rs` is the only
  line touched outside the ticket's crates (handoff noted). Left in the
  NES refused bucket: TQROM (3), Jaleco SS88006 (4), and the multicart /
  unlicensed tail that stays out on purpose.

  Gate: workspace **1862 passing / 0 failed / 36 ignored**, clippy clean,
  arch OK, local-gate exit 0.

- **W14-17 — MMC5 slice 2: ExGrafix, the vertical split, RAM in the
  PRG windows** (2026-09-17). NES census, same 1281 archives:
  **1222 -> 1222** render (unchanged, as a correctness ticket should), uniform 6, refused 53, crashed **0**, timed out **0**. A correctness ticket, not a boot one: slice 1 booted
  every MMC5 title; this makes them draw what the board draws.

  **Four more `Mapper` seams, all `None`/off for every other board.**
  `prg_ram_window(addr)` answers a byte offset into the bus's one 8 KiB
  PRG RAM when a `$5113-$5116` window has bit 7 clear; the bus keeps
  owning the bytes (it already serves `$6000-$7FFF`), so no second copy
  of "the" PRG RAM enters the save state and the mapper holds no new
  state for it. Real boards can address 64 KiB across several chips;
  every RAM window here aliases the one chip modulo 8 KiB, written down
  in the module doc. `chr_rom_full`, `ext_attribute_mode` (`$5104` = 1
  plus `$5130`'s high bits) and `vertical_split` (`$5200-$5202`) are
  pushed to the PPU with the rest of the mapper view, on load too.

  **The background fetch takes them in place.** In the NT and AT phases
  the split substitutes the extended RAM (nametable at `$000`, attributes
  at `$3C0`) at its own row from `$5201`; ExGrafix reads the ext RAM
  byte at the tile's own offset for palette (bits 6-7) and 4 KiB CHR
  bank (bits 0-5 with `$5130`); the pattern phase then reads the split's
  `$5202` bank or the per-tile bank from the full CHR ROM, falling
  through to the ordinary window on CHR-RAM carts. Register decode is
  cited to nesdev.org/wiki/MMC5 (verified by fetch 2026-09-17, after the
  implementer flagged it unverified). Recorded approximation: the split
  column reads `v`'s coarse X where the MMC5 counts fetches itself, so a
  horizontal scroll shifts the split by the same amount. Acceptance
  item 4 (Castlevania III's status-bar split and Uncharted Waters' map
  screens by eye against a reference emulator) is **not done** — it
  needs Brad and a reference emulator; left on the ticket.

  Gate: workspace **1868 passing / 0 failed / 36 ignored**, clippy
  clean, arch OK.

- **W14-18 — rf-cart accepts DSP-1 carts** (2026-09-17). First ticket
  under Brad's D-010 ruling. The chipset byte's DSP family (coprocessor
  nibble 0, hw 3-5) now parses as `Coprocessor::Dsp1` with a `DspWindow`
  (bank ranges, DR and SR offset ranges) chosen from map mode and ROM
  size: the snes9x superset ranges, with snesdev's narrower documented
  ranges inside them, both cited in the doc comment. DSP-2/3/4 share the
  header signature and are deliberately taken as DSP-1 here (law 5: no
  title identification in engine code). Every other family still
  refuses with the unchanged FR-CORE-013 text, one new test per branch.
  **Handoff into rf-snes:** the crate's own "every coprocessor family is
  refused" test caught the half-boot this created, so `SnesSystem::load`
  refuses `Dsp1` until W14-19 lands the HLE. Gate: workspace **1875
  passing / 0 failed / 36 ignored**, clippy clean, arch OK.

- **W14-20 — UI freeze on m4max** (2026-09-17). Found by Brad's first
  run of the release build on the new workstation: the window froze at
  points of Castlevania III's title sequence and the whole machine
  slowed. Stack samples during a freeze showed the main thread idle in
  AppKit's event wait in every sample while the core thread emulated
  normally, and RSS growing 394 MB -> 2826 MB at ~15 MB/s: the core->UI
  `CoreEvent` channel was unbounded, so a UI that stopped repainting
  turned every 60 Hz `FrameMsg` into retained memory. **Fix:** the core
  drops a frame once `MAX_PENDING_FRAMES` (2) are unconsumed, and calls
  a waker the app installs (`egui::Context::request_repaint` from the
  core thread) after every delivered frame, so a lost winit redraw
  cannot stall the picture; `main.rs` installs `env_logger` (silent
  unless `RUST_LOG`). Verified by Brad: smooth, RSS flat at 178 MB,
  zero dropped frames, so the winit-side root cause of the lost
  repaint stays unproven and the logger is there for next time.
  **Second defect, same session: no sound.** The `audio` and `gamepad`
  features are opt-in and no build that day enabled them, including
  `scripts/release.sh`; the script now passes both. Gate: workspace
  **1877 passing / 0 failed / 36 ignored**, clippy clean, arch OK.

- **W14-19 — DSP-1 HLE, slice 1** (2026-09-17). First chip under
  D-010. Clean-room from the SNES Development Manual Book II's DSP-1
  section (archive.org OCR), snes.nesdev.org/wiki/DSP-1 and fullsnes —
  no emulator source (NFR-011). `rf_snes::dsp1` is the command-level
  state machine: command byte in 8-bit mode, parameters and results as
  16-bit words low byte first (a recorded judgment call: the manual's
  timing figures did not survive OCR), DR reads `$80` when idle so a
  read past the end of output cannot start a command, RQM always ready
  because an HLE is never busy. Commands: §5.1 general (00h/20h
  multiply, 10h inverse, 04h triangle), §5.2 vector (08h radius, 18h
  range, 28h distance with the DSP-1B-correct result), §5.3 coordinate
  (0Ch rotate, 1Ch polar) and the test commands (0Fh, 1Fh, 2Fh
  version = `$0101`, DSP-1B), each with a vector test. The bus routes
  the cart's `DspWindow` (W14-18) to the chip ahead of the generic map,
  `peek` never advances it, and its state rides in the CPU save region
  with a mid-command round-trip test. SNES census, same 1265 archives:
  **refused 150 -> 138, rendered 1001 -> 1012**, uniform 115, crashed
  **0**, timed out **0**; Super Mario Kart and Pilotwings render their
  title screens. One DSP-family title did not move; named in
  TESTING.md as unexplained. W14-21 filed for §5.4-5.6 (projection,
  raster, attitude), which is what the Mario Kart track needs. Gate:
  workspace **1898 passing / 0 failed / 36 ignored**, clippy clean,
  arch OK.

- **W14-22 — MMC5 PRG RAM banking, two-chip boards** (2026-09-17).
  Found by Brad's by-eye check of W14-17: Uncharted Waters went to
  gibberish right after character creation. A bisect build at 0af9310
  was gibberish from the start, so W14-17's ExGrafix had fixed the early
  screens and this was a second defect. The cart is ETROM (nesdev board
  list; NES 2.0 byte 10 = `$77`, 8 KiB PRG-RAM + 8 KiB PRG-NVRAM on two
  chips); rf-nes had one fixed 8 KiB array and the mapper never handled
  `$5113`, so both chips aliased. **Evidence before code:** a probe on
  the `$5113` write showed the game selecting chip 1 in frame 0.
  **Fix:** PRG RAM sized from the header (8 KiB floor, 64 KiB cap);
  `Mapper::set_prg_ram_len` / `wram_offset` / `prg_ram_write_enabled`
  with defaults that leave every other board untouched; MMC5 decodes
  `$5113` chip and page (two-chip boards split on bit 2, single-chip
  boards mirror), the RAM-mapped PRG windows follow the same rule, and
  `$5102`/`$5103` write protect is modelled with nesdev's reset values.
  Handoff: rf-cart's `NesHeader` gains `prg_nvram_size`. Verified by
  Brad on m4max: Uncharted Waters plays past character creation, which
  completes W14-17's by-eye item for both titles. NES census, same 1281 archives: **1222** render, 6 uniform, 53 refused, crashed **0**, timed out **0** (unchanged). Gate:
  workspace **1909 passing / 0 failed / 36 ignored**, clippy clean,
  arch OK.

- **W15-01 — library launch gestures and selection focus** (2026-09-17,
  first Wave 15 ticket, lane A). Double-click on a title, Enter, and
  gamepad Activate (already an Enter event via `ui_nav.rs`) launch the
  selection; a single click only selects; ArrowUp/Down/Home/End move it
  and scroll it into view; all of it is gated off while the search box
  has focus. Selection is the entry's path, not an index, so a filter
  change cannot point it at the wrong game. The title label senses the
  clicks: a whole-row interact registered after the row's children took
  every click including the Play button's (proved with a kittest probe),
  so the row keeps Play and the label carries the gesture. The 2 px
  accent focus ring is asserted at WCAG 2.2 non-text 3:1 against both
  row surfaces in both palettes. Gate: workspace **1911 passing / 0
  failed / 36 ignored**, clippy clean, arch OK.

- **W16-03 — atmosphere-layer detector, shadow rung** (2026-09-17, first
  Wave 16 ticket, lane B). The fog-as-steam idea starts with an honest
  detector: a SNES background plane is an atmosphere candidate when its
  sub-screen pixels carry Add or AddHalf colour math on at least half the
  samples over 30 frames (snes.nesdev.org/wiki/Color_math), it scrolls at
  most 2 px/frame and at most half the dominant plane's speed, and shows
  at most four distinct 8x8 tiles per frame. Shadow by construction: the
  detector has `observe` and `report_card` and no way to act.
  `SceneLayer::ExtractedBg` gets its first producer, the candidate's
  pixels and scroll, emitted for the report only. The red fixture is a
  synthetic frame sequence because this workstation has no cc65; the
  plain scene and a Super Metroid-style palette-cycling scene must not
  trigger, and they don't. Gate: workspace **1922 passing / 0 failed / 36
  ignored**.

- **W16-01 — GPU pass benchmark harness and local AI spike** (2026-09-17,
  lane C). `bench-passes` times the shader chain and a compute stand-in
  for a neural pass at 256x240 and 512x448 and writes
  `docs/evidence/gpu-passes.json`, validated like the local gate. On the
  M4 Max under Metal the shader chain sits near 1.7 ms p95 and the
  neural stand-in at 3 to 5 ms; MetalFX spatial measured 25 ms in a
  synchronous single-buffer run; an ONNX Real-ESRGAN-class model took
  about 55 s per 256x240 frame on both the CPU and CoreML providers.
  The frame-budget gate is set at p95 under 16.67 ms (D-012). The ONNX
  figure is recorded with a caveat: identical CPU and CoreML timings on
  a static 64x64 fp32 export mean the CoreML provider fell back to CPU,
  so W16-07 re-measures with a compact, dynamic-shape model before any
  real-time decision. Model and runtime are fetched by pinned scripts
  into the ignored cache with a licence ledger; nothing is vendored.
  Gate: workspace **1909 passing / 0 failed / 36 ignored**.

- **W15-04 — themed modals and toasts** (2026-09-17, lane A). The
  save-slot overwrite confirmation, a new quit-with-unsaved-state
  question, and the crash report now use `egui::Modal`: dimmed backdrop,
  outside click or Escape dismisses. Non-blocking status gets toasts:
  ROM folder added, an explicit rescan with its count, state saved to a
  slot, and script errors, which until now were a status string nobody
  was sure to see (user story E7-S1). The planned `egui-notify` crate has
  no release for this workspace's egui 0.35, verified in the fetched
  sources, so the stack is a small in-crate module keyed off egui's own
  clock so the headless harness can expire toasts deterministically; the
  choice is written in `toast.rs` for the day the workspace moves to
  egui 0.36. The test proves a modal blocks the click beneath it and its
  backdrop dismisses it, and that a toast expires while the core keeps
  advancing. Gate: workspace **1913 passing / 0 failed / 36 ignored**,
  clippy clean, arch OK.

- **W16-05 — room-grid collision and the solidity mask** (2026-09-18,
  lane B). The room-grid decoder family now reads a `collision` table
  and bit names the way metatile screens already did, producing a
  per-tile attribute byte per decoded room, and `solidity_mask` turns
  tiles plus table plus the name of the solid bit into the mask the 3D
  compositor will extrude, for visited and decoded screens only
  (non-goal #11); a test renders a 3x3 room to ASCII. The mask is not
  yet a field on the decoded-level scene layer because that layer is
  constructed in the app crate, which W16-06 owns. Profiles: the
  fixture-sourced metatile profile carries a real table; a new Legend
  of Zelda profile declares only what Data Crystal's RAM map publishes
  and leaves collision undeclared with the reason written in, rather
  than invent an address. Gate: workspace **1932 passing / 0 failed /
  36 ignored**.

- **W15-02 — recently played, favourites, sort** (2026-09-18, lane A).
  Every launch records a play count and last-played time in the
  per-game settings keyed by ROM hash; a star per row or Space on the
  selection marks a favourite. Recently played and Favourites are
  radio chips beside All/NES/SNES; sort offers Title, Last played and
  Console, and with an empty search the default order is recent-first
  with never-played titles after. Filtering and sorting is one pure
  function with thirteen unit tests, and a headless scenario launches
  a game, closes it, and finds it alone under Recently played. The
  toolbar became two rows: one row overflowed the window and handed
  clicks in the overlap to the wrong widget, which the scenario caught.
  Gate: workspace **1941 passing / 0 failed / 36 ignored**, clippy
  clean, arch OK.

- **W11-06 — ten curated profiles, reached eleven** (2026-09-18, lane
  B). Blocked since August on "permitted is not verifiable"; D-009 and
  the local No-Intro library made it checkable. Four commercial titles
  join the five fixtures and the Zelda profile: Super Mario Bros.,
  Metroid, Super Mario World and Super Metroid, each clean-room from
  published RAM maps and each verified live against the local dump
  whose sha256 the profile records, with the rows read and the values
  seen written in the profile header (energy 99 and area 6 Ceres for
  Super Metroid, timer 400 for SMB). Rows that never settled were
  dropped rather than guessed, and no profile declares a decoder
  because no public document gives a citable table address; that is
  the honest state, and it is what the Diorama tier-two work will
  need to extend. `profiles/README.md` indexes all eleven; the D-009
  recipe is in GAME_PROFILES.md §3. Validators all green.

- **W14-21 — DSP-1 HLE slice 2** (2026-09-18, lane C). The rest of the
  command set, clean-room from the SNES Development Manual: attitude
  A/B/C, object-to-global and global-to-object conversion, inner
  product, gyrate and the double-precision range follow the manual's
  equations; projection parameter setting, raster, object projection
  and screen point have no equations in the OCR and are reconstructed
  as a pinhole camera, marked as reconstruction throughout. On Super
  Mario Kart and Pilotwings the unknown-command counter reads zero once
  an undocumented `$80` no-op the games send before any real command was
  traced and written down, and a raster stream abandoned without its
  terminator now closes correctly. Census unchanged at 1012 / 115 / 138,
  both titles rendered: raster output is documented as DMA-drained and
  DMA sourcing from the DSP data register is unconfirmed in this build,
  recorded as the follow-up rather than assumed. The "thirteenth DSP
  title" never existed: Metal Combat is OBC-1. Brad's by-eye check of
  the track and the flight view is pending. Gate: workspace **1937
  passing / 0 failed / 36 ignored**.

- **W15-03 — context menu and one Game Settings window** (2026-09-18,
  lane A). Right-click on a library row, or Start on the focused row
  with a pad, opens Play, Play in mode, Favourite, Game settings, Show
  in Finder and Hash info. Mode, De-flicker and the Heuristics ladder
  leave the Enhance menu for a single Game Settings window that opens
  identically from the row menu, the Enhance menu and the overlay, so
  there is one place to change how a game runs. Start had been a dead
  end in the pad bridge; it now does the thing the controller-first
  ticket already promised. The reveal command takes its platform as a
  value, so the Finder, Explorer and xdg-open shapes are all tested on
  this machine. Gate: workspace **1955 passing / 0 failed / 36
  ignored**, clippy clean, arch OK.

- **W16-04 — fog and steam pass** (2026-09-18). The first Diorama
  effect that draws. A WGSL pass takes the atmosphere plane the W16-03
  detector found and uses the plane's own pixels as a density map:
  three scrolled octaves with time-driven drift, colour blended toward
  a fog tint, alpha left alone so the accurate silhouette is never
  hidden, which the golden asserts. The renderer stays independent of
  the enhancement crate; the app shell converts the layer to a density
  texture and its scroll to drift. On the M4 Max the pass costs about
  2.3 ms p95 at 256x240 and 3 ms at 512x448, recorded in the GPU
  evidence, and a rolling-p95 budget gate switches it off above 16.67
  ms and back on below 13. The heuristic joins the Game Settings
  ladder, the badge says "Atmosphere: fog" only when active, and
  hold-to-peek shows the original. Left open: a profile-pin field in
  the profile schema, and Brad's by-eye check on a real fog scene once
  the detector is set Active for that game. Gate: workspace **1984
  passing / 0 failed / 39 ignored**, clippy clean, arch OK.

- **W16-10 — profile pin for the fog plane** (2026-09-18, lane B). A
  profile may now declare `[atmosphere]` with the plane index, an
  optional tint and strength, and the ladder rung to pin, validated per
  console. The enhancement crate applies it as a pin that skips
  detection, and the app calls that at the point where the loaded
  profile and the per-game ladder meet. The fixture profile carries the
  table at shadow purely to exercise the schema; no commercial profile
  names a plane without a public source, so A Link to the Past waits
  for the detector to find its plane empirically. Gate: crate tests
  green, workspace **1995 passing / 0 failed**, arch OK.

- **W15-05 — thumbnails and the card grid** (2026-09-18, lane A). The
  library the spec drew in §3.1, in its local-only form. Each game's
  thumbnail is chosen by one pure rule: the newest save-state
  screenshot, else a first-frame capture taken once on the first boot
  that draws something non-uniform and stored through the cache under
  its existing size cap, else a PNG from a user art folder matched by
  normalized title. A Grid/List toggle in the toolbar persists; cards
  carry the title, a console badge, and badges for a matched profile,
  saved states and enhanced settings, and share selection, favourite,
  context menu and launch code with the rows so the list stays a full
  view of its own. Games without art get a console-tinted placeholder,
  never a picture. The libretro fetch under D-011 is W15-09. Gate:
  workspace **2005 passing / 0 failed / 39 ignored**, clippy clean,
  arch OK.

- **W16-11 — how the DSP-1 raster is drained** (2026-09-18, lane C).
  Traced with a pad-driven run instead of an idle one: Super Mario Kart
  and Pilotwings both read the raster output by CPU polling, tens of
  thousands of data-register reads per 600 frames, and never by DMA or
  HDMA, which reverses the assumption W14-21 recorded from an idle
  trace. No transfer logic changed: DMA and HDMA already resolve A-bus
  bytes the way the CPU does, so the data register advances per byte
  either way, and two new tests pin fixed-address DMA and indirect HDMA
  into the Mode 7 registers against a CPU-driven reference. Census
  unchanged. The reconstructed projection and raster maths is exercised
  for real now, so Brad's by-eye check of the track decides it. Gate:
  workspace **1986 passing / 0 failed**, arch OK.

- **W15-06 — app hotkeys** (2026-09-18, lane A). Save state, load
  state, fast-forward while held, screenshot and hold-to-peek, with the
  spec's defaults F5, F9, Tab, F12 and backtick, in an App section of the
  Controls window kept in its own table and file so a key or pad button
  can never serve both a game action and an app action; both remap
  flows now refuse the overlap with an inline message, which no flow
  had before. Fast-forward turns the pacer off for the hold and, as a
  found bug, also skips the audio-clock wait the pacer branch had never
  consulted. The overlay menu shows each action's binding, so the keys
  are learned by seeing them. Gate: workspace **2031 passing / 0 failed
  / 39 ignored**, clippy clean, arch OK.

- **W16-02 — Upscale Studio, first slice** (2026-09-18, lane A). The
  offline AI path from D-012 is wired end to end: captured tiles are
  grouped into animation sheets, each sheet goes through the upscaler
  once, an edge mask keeps transparent pixels transparent and an
  optional re-quantisation blends only between a tile's own colours,
  and the result is written as a Mesen-compatible pack with the model's
  name and licence in its manifest. A studio window shows original and
  upscaled tiles side by side with approve, reject and replace, runs on
  a background thread, and re-imports the written pack through the
  app's own loader to prove it. The fetch script offers two Real-ESRGAN
  ONNX exports, BSD-3 upstream, fetched into the cache with their
  hashes. The gap is stated plainly: both exports are static-shape and
  the upscaler does not tile, so a real model run fails with a toast
  instead of a pack; W16-12 adds tiled inference. Gate: workspace
  **2054 passing / 0 failed / 40 ignored**, clippy clean, arch OK.

- **W16-12 — tiled ONNX inference and honest AI numbers** (2026-09-18,
  lane C). The upscaler now reads a model's declared input size and
  tiles any sheet into it with reflection padding and feathered
  overlaps, proven byte-exact against whole-image upscaling on the
  stub, so both ledgered Real-ESRGAN exports run end to end and the
  studio produces real packs. The measurement that matters: the compact
  model costs about 335 ms per 256x240 sheet on this M4 Max, and CoreML
  changes nothing, which reads as a silent CPU fallback that ort's API
  cannot confirm or deny. That is twenty times the real-time gate, so
  the offline studio is the AI path on this hardware and W16-07 now
  carries the options: MetalFX, a purpose-trained tiny model, or close
  as measured. No permissively licensed dynamic-shape model exists; the
  search is in the ledger. Gate: crate tests green with fixtures, arch
  OK, GPU evidence 18 rows.

- **W7-17 — SPC700 timer reads** (2026-09-18, lane C). Parked since
  August on a ruling that came on 2026-09-04. blargg's spc_timer ROM
  now prints PASSED TESTS: the shared-clock tick for a `$FD-$FF` read
  was charged before the read sampled and cleared the 4-bit counter, so
  a timer edge on that very cycle could erase an increment, which
  blargg's hardware note says never happens. Reads of the register page
  now sample first and tick after; writes keep the old order, since
  swapping them too regresses the ROM. spc_mem_access_times stays red
  by ruling D-3, and its test now asserts the red so a future pass is
  noticed rather than silently absorbed. Lesson RF-L-14 records the
  general rule. Gate: rf-snes 313 passing, blargg 3 of 3 in release,
  the ignored SNES suites exit 0, arch OK.

- **W16-06 — geometry layer and the diorama compositor, first slice**
  (2026-09-18, lane A). Tier two of the Diorama plan exists as
  rendering code: a Geometry scene layer carries a solid mask and a
  depth per tile from a decoded level's own collision table, never a
  guess; a pure mesh builder turns it into a ground plane, boxes for
  solid tiles with textured tops and shaded sides, and upright sprite
  billboards at their footprint with soft contact shadows, drawn back
  to front; a WGSL pass views it from a fixed 52-degree pitch and costs
  about 2 ms p95, behind the shared budget gate. The feature row reads
  "Diorama: walls" and is offered only in Game-Aware mode on a profile
  with a collision table. Found on the way: the app's profile-matched
  flag had stopped being assigned, so every profile-gated feature row
  was dead; fixed at its one site. Not yet done: the live on-screen
  wiring, filed as W16-13, so the walls are not visible in play yet;
  billboards assume 8x8 sprites; camera framing is a heuristic. Gate:
  workspace **2074 passing / 0 failed / 40 ignored**, clippy clean,
  arch OK, GPU evidence valid.

- **W16-13 — the diorama in the live view** (2026-09-18, lane A). The
  walls now stand up on screen. The pass renders synchronously each
  frame under the shared budget gate, at about 2 ms, and its output
  becomes the active view; hold-to-peek takes precedence over both the
  ultrawide and the diorama views; switching it off clears it the same
  repaint. Sprite billboards honour 8x16 mode by carrying the PPU's
  sprite height on the frame message, which needed a two-line additive
  accessor in the NES core, recorded as a handoff. The camera now fits
  the decoded screen's bounding sphere to the viewport, and a test shows
  the old fixed distance clipped a wide grid. Found and fixed: the
  Enhance dock's Diorama checkbox never wrote its setting. The by-eye
  check on the fixture room is Brad's. Gate: workspace **2098 passing /
  0 failed / 42 ignored**, clippy clean, arch OK.

- **W15-07 — theme tokens and typography** (2026-09-18, lane A). One
  token set now feeds the UI: background, surface, ink, muted, line,
  accent and its soft form, the three semantic colours with soft forms,
  radii and a spacing scale, derived by pure mixing from the palettes
  the accessibility module already measured, with a new light palette
  cleared at AAA and high contrast re-derived rather than hand-tuned.
  IBM Plex Sans in two weights is embedded under its OFL licence with
  the notice beside it, replacing egui's bundled face whose licence the
  project's rule does not admit; a second face was not available
  offline, which the ticket note records. Toasts, modals, cards and the
  console tint read tokens instead of literals. Motion stays at the
  ceiling: card hover elevation and a short modal fade. Gate: workspace
  **2108 passing / 0 failed / 42 ignored**, clippy clean, arch OK.

- **W16-08 — MetalFX spatial scaler** (2026-09-18, lane A). Apple's
  first-party upscaler now sits in Settings › Video as "MetalFX
  spatial" on Macs that support it, disabled with the reason elsewhere.
  The scaler shares wgpu's own Metal command queue through the hal
  layer, double-buffers its textures and never waits; pipelined it costs
  0.7 to 0.8 ms per frame at both sizes, so the 25 ms recorded by the
  W16-01 spike was a cold synchronous run, not the cost of the pass.
  Because it upscales the same pixels and never touches the simulation
  it is a scaler, not an enhancement: usable in Accuracy Mode, off by
  default on a fresh install, shown as a badge suffix rather than a
  ladder entry. Temporal mode accepted zero motion vectors in a probe
  and stays unshipped until measured. Two integration traps are written
  into the module for the next person: wgpu batches texture writes
  until the next submit, and the double buffer flips after each scale.
  Gate: workspace **2118 passing / 0 failed / 42 ignored**, clippy
  clean with and without the feature, arch OK.

- **W16-09 — Mode 7 as pitched 3D, first slice** (2026-09-18, lane C).
  The SNES core now emits its Mode 7 registers on the event stream when
  a subscriber asks and the PPU is in mode 7, one settled value per
  frame for now; the plane texture is rebuilt from VRAM and CGRAM at a
  higher density in the bsnes-hd manner; and the renderer draws it as a
  ground under the diorama camera, mapping the matrix scale to a ground
  extent, at about 3 ms per frame with a synthetic golden pinned. The
  mapping is a stated approximation, and the live play-view wiring plus
  per-scanline capture are W16-14, so nothing changes on screen yet and
  the Mario Kart check waits for that. One exhaustive-match line in the
  app's debug dock had to change to keep the build green, recorded as a
  handoff. Gate: crate tests green, workspace **2122 passing / 0
  failed**, arch OK, GPU evidence valid.

- **W15-08 — controller-first library** (2026-09-18, lane A, the last
  Wave 15 screen ticket). The app now knows which device was used last;
  with a pad active the focused card or row gets a 4 px ring in a
  stronger accent and the whole UI steps up a type size, reverting the
  moment the mouse or keyboard moves. Four-direction navigation and
  Start for the context menu ride the existing pad bridge, so there is
  still one input path. Found on the way: egui's own arrow-key focus
  search had been silently overriding the pad's selection at the end of
  every pass; with that cancelled, the focused widget is exactly what
  AccessKit reports, which the test asserts. Gate: workspace **2126
  passing / 0 failed / 42 ignored**, clippy clean, arch OK.

- **W15-09 — opt-in box art fetch** (2026-09-18, lane A, the last Wave
  15 ticket). Under ruling D-011 the library can now fetch box art from
  libretro-thumbnails, and only when the Settings › Paths toggle is on,
  off by default. A worker thread drains a small queue, one attempt per
  title per session, results come back over a channel with the repaint
  wake-up, and the art lives in its own size-capped cache. Attribution
  appears in Settings and on card hover, and a network dot marks any
  card whose picture was fetched, so nothing implies local when it was
  not. TLS uses rustls with the OS trust store rather than a vendored CA
  bundle; a documented per-crate licence exception covers an unreachable
  fallback, and cargo-deny, now installed here, reports the tree clean.
  One defect was caught only by the ignored live fetch, which the fake
  client cannot exercise: the agent had to be told to use the platform
  verifier or ureq panics inside TLS. It now returns a real PNG. Gate:
  workspace **2162 passing / 0 failed / 43 ignored**, clippy clean,
  arch OK.

- **W16-14 — Mode 7 ground in the live view** (2026-09-18, lane A, the
  last ticket of the Waves 15-16 loop). The SNES core now reports the
  Mode 7 matrix at the top and bottom visible lines, and the whole
  per-line table only when HDMA changed it mid-frame, all read from the
  per-line state the PPU already keeps, so nothing new is captured and
  nothing allocates in the common case. The renderer turns the ratio of
  top to bottom scale into a camera pitch between top-down and a racing
  view, and the app rebuilds the plane texture only when VRAM or CGRAM
  change. A new per-game row, "Diorama: Mode 7", needs Enhanced mode and
  a live mode-7 screen and no profile at all, since the geometry comes
  from the hardware's own transform. Brad's by-eye on Mario Kart and
  Pilotwings is the check that decides whether the horizon lands where
  the game puts it. Gate: workspace **2171 passing / 0 failed / 43
  ignored**, clippy clean, arch OK.

- **W17-01 — SA-1 slice 1: the cart and the SNES-side map** (2026-09-18,
  Wave 17 under D-013). The loader now accepts the SA-1 board when the
  chipset byte and map mode $23 agree, and the SNES side of the memory
  map is in: the four ROM bank registers with their per-register direct
  bit, BW-RAM in its own banks and through the $6000 window, I-RAM at
  $3000, and the register window stored raw so the next slice finds
  every byte, all cited to fullsnes's SA-1 chapter. Census: refused 138
  to 130, rendered 1012 to 1015, uniform 115 to 120. The library has
  eight real SA-1 carts, not eleven: the other three were junk-header
  dumps that only looked like SA-1 and stay refused. All eight now boot
  the SNES-side code and sit at a blank screen, which is the honest
  state before the second CPU exists. Gate: workspace **2189 passing /
  0 failed / 43 ignored**, clippy clean, arch OK.

- **W17-02 — SA-1 slice 2: the second CPU** (2026-09-18). The SA-1 is
  now a second instance of the SNES CPU core over its own bus, owned
  next to the shared I-RAM, BW-RAM and ROM so nothing is copied, and
  run to catch up with the main CPU on the master clock after every
  instruction, with a flat cost model for contended memory that slice 4
  will refine. Reset, wait, both directions of IRQ and NMI, the message
  nibbles, the vectors and the status registers follow fullsnes's two
  control sections, each with tests, and the SA-1's vectors always come
  from its ports rather than ROM. Kirby Super Star, Kirby's Dream Land
  3 and both PGA Tour games render; Power Rangers Zeo and Super Mario
  RPG stay blank, the latter with its SA-1 spinning and no message ever
  exchanged, which points at the DMA and arithmetic units of slice 3.
  Gate: workspace **2200 passing / 0 failed / 43 ignored**, clippy
  clean, arch OK.

- **W17-03 — SA-1 slice 3: the units** (2026-09-18). DMA bounded by its
  count register, character conversion in both types one row per
  handshake, the arithmetic unit, the variable-length bit reader, the
  timer riding the PPU's own dot clock, write protection on both sides,
  and the bitmap projection of BW-RAM, every register cited to fullsnes.
  Two real titles corrected the protection model before close: Kirby
  Super Star sets the protected-area floor to its whole RAM and then
  unlocks, so the floor is stored but not enforced; Kirby's Dream Land 3
  writes BW-RAM from the SA-1 side with only the SNES-side enable set,
  so the two enables are one shared gate, which is how fullsnes words
  them. All four Kirby and PGA titles render. Power Rangers Zeo runs
  with interrupts firing and video memory filling but keeps forced blank
  on within the census budget; Super Mario RPG's main CPU polls the APU
  port before it touches the SA-1 again, an audio handshake outside this
  arc. Gate: workspace **2210 passing / 0 failed / 43 ignored**, clippy
  clean, arch OK.

- **W17-04 — SA-1 slice 4, and the arc closes** (2026-09-18). The flat
  penalty from slice 2 becomes the documented model: the SA-1 runs at
  full rate on its own memory and at half rate on ROM or BW-RAM in any
  step where the SNES side touched the same device, per fullsnes's DMA
  speed table, with the one unmodeled case stated. A hand-assembled
  cart running real code on both CPUs proves determinism and a mid-DMA
  save-state round trip. Power Rangers Zeo's forced blank lifts around
  frame 4,800 and returns in its attract loop, so it stays uniform with
  a named cause rather than a stretched budget. Super Mario RPG is not
  an SA-1 problem at all: its SPC700 halts during the boot upload so
  the port it polls never changes, a named APU cause for the next audio
  ticket. Five of the eight SA-1 archives render, none writes an
  unknown register, and the census holds at 1017 render, 118 uniform,
  130 refused, 0 crashed, 0 timed out. Gate: workspace **2213 passing /
  0 failed / 43 ignored**, clippy clean, arch OK.

- **W14-23 / W14-25 blocked, W14-24 done — the SMRPG boot upload was
  a divider-timing bug** (2026-09-19). W14-23's two stages refuted the
  IPL-handshake framing and three ranked mechanisms by trace, and pinned
  Super Mario RPG's SPC halt to its own driver storing ~51 KB of
  3-byte packets into a 46 KB span, wrapping through ARAM `$0000` and
  stamping its own code page. Since the SPC consumed exactly what the
  65C816 sent, W14-24 traced the producer: the packet count comes from
  the `$4204-$4217` hardware divider, which `SnesBus::tick_math` stepped
  once per bus access, so the game's internal-only filler (`INY`, `NOP`)
  never advanced it and the quotient read landed mid-shift (`0x8021`
  packets instead of 33). The unit now steps once per 6 master cycles of
  the instruction's access cost — documented honestly as an over-credit
  of slow accesses that compensates for the unmodelled internal cycles
  (fullsnes: the divider counts CPU clocks, 16 for divide), never a late
  finish. Census, run twice with the new per-title `RF_CENSUS_OUT` TSV:
  1017/118/130 -> **1019/116/130**, and the only two rows that changed
  are the two Super Mario RPG dumps. W14-25 (Super Ninja Boy) is blocked
  with a named cause: the game's own DMA channel 0 race between a
  synchronous 16 KB VRAM fill and the NMI handler's latch drain, which
  storms only when the fill straddles a vblank edge; the original
  "M clear at STZ $4305" reading was a disassembler artefact. Gate on
  the closing commit: see its trailer.

- **W14-26 done, W14-27 blocked — DMA channel registers become
  readable** (2026-09-20). NHL 95 sets its direct page to `$4300` and
  parks a 24-bit pointer in DMA channel 1's address bytes; this
  emulator returned open bus for every `$43xx` read (fullsnes: all of
  `$43x0-$43xA` are R/W, "8x12 bytes of read/write-able memory"), so
  the pointer came back as garbage, a jump landed in register space,
  and a stray-interrupt absorber leaked six stack bytes per pass until
  the stack underflowed into ROM. One read path plus a unit test.
  Census 1019/116/130 -> **1037/98/130**: eighteen titles moved to
  rendering and none regressed (the EA Sports line, Secret of Mana,
  Earth Defense Force, MechWarrior 3050, Ms. Pac-Man, We're Back!).
  W14-27 (Soul Blazer) is blocked honestly: the SPC dispatcher, jump
  table and command byte are byte-exact against ROM and the `$FE`
  command indexes four slots past the table's last entry into zeroed
  work RAM, but the sequencer's fetch loop that produced `$FE` was not
  disassembled, so "hardware does the same" is not claimed; that loop
  is the named next step. Gate: workspace **2217 passing / 0 failed /
  43 ignored**, clippy clean, arch OK.

- **W14-31 done, W14-29 / W14-30 blocked — the per-line PPU record
  now reaches composition** (2026-09-20). W14-29's IRQ event log
  cleared Mystic Quest's raster chain of any timing fault and instead
  found that the frame-start hook wiped every per-line register record
  before the frame was composed, so the W13-02 latching machinery had
  never reached the renderer. W14-31 swaps the live per-line buffers
  into a completed set at the frame boundary and composes from
  completed, then live, then raw registers (the third tier keeps the
  W13-02 bare-PPU tests honest). Census 1037/98/130 -> **1054/81/130**:
  seventeen titles moved to rendering and none regressed, among them
  all three Mystic Quest dumps, Cybernator, The Pagemaster, The Peace
  Keepers, Ranma 1/2, Taz-Mania, and two titles whose earlier verdicts
  are now partly superseded, Power Rangers Zeo and Super Ninja Boy.
  W14-30 (Soul Blazer) is blocked narrowly: the sequencer's fetch loop
  and its init table are byte-exact to ROM, and the `$FE` command byte
  is runtime-written by a writer not yet identified. Gate: workspace
  **2219 passing / 0 failed / 43 ignored**, clippy clean, arch OK.

- **W14-28 done — a second divider-timing gap, and WAI now wakes on a
  masked IRQ** (2026-09-20). The Flintstones' BRK storm traced back, past
  two wrong "game-side" verdicts, to a `$4216` remainder read after eight
  `NOP`s that returned a stale value: single-access instructions carry an
  internal cycle the access-cost model never charged, so the divider was
  two steps short of its sixteen. The math unit now gets one extra
  internal-cycle credit per single-access instruction (WDC: no
  instruction runs in fewer than two cycles). That alone regressed Full
  Throttle (Beta), which the trace showed parked in `WAI` with a masked
  IRQ asserted — a pre-existing defect: per the WDC datasheet WAI resumes
  on IRQ regardless of the I flag, and this CPU never did. Both fixed
  with unit tests. Census 1054/81/130 -> **1061/74/130**: seven titles
  moved to rendering (Flintstones, Samurai Shodown x2, Clay Fighter x3,
  Kawasaki Superbike Challenge), none regressed against main; Jungle
  Strike now first varies at frame 991 and stays a named follow-up.
  Also today: the peterlemon goldens were re-pinned after W14-31 changed
  composition (six frames re-dumped and inspected), and a
  `manual_is_multiple_of` lint that only `clippy --tests` sees was
  cleared. Gate: workspace **2222 passing / 0 failed / 43 ignored**,
  clippy clean, arch OK.

- **W14-34..W14-38: the re-triage and its three families** (2026-09-20).
  W14-34 re-probed all 74 remaining uniform titles: four are slow boots
  (Knights of the Round, Jungle Strike, Justice League Task Force beta,
  Undercover Cops), the rest fall into raster/IRQ (25), APU handshake
  (23), DMA/mapping (11) and a short tail. W14-36 fixed the DMA family's
  real cause in the cartridge loader: a LoROM cart whose map-mode nibble
  says HiROM was addressed as HiROM, so reset read a zero vector; the
  header's winning location now decides. Census 1061/74/130 ->
  **1066/69/130** (WWF Super WrestleMania and four betas). W14-35 found
  the raster/IRQ family healthy and fixed one fidelity gap (RDNMI bit 7
  also clears at vblank end, per fullsnes; no census change), which
  reclassified those titles as forced-blank waits; W14-38 then traced the
  Quintet trio into the same APU handshake deadlock class as W14-33's
  Rival Turf!, Super Turrican and Wario's Woods. W14-37 charged the IPL
  boot handoff's cycles from the published listing but its census was a
  +7/-7 trade, so it is held. The evidence points at one root: the
  65C816 never charges internal cycles, so the CPU outruns the SPC and
  the raster (W14-24/W14-28 were local patches over it) — W14-39 is
  charging them for real, pinned by the singlestep vectors' cycle lists.

- **W14-39 done — the 65C816 finally pays for its internal cycles**
  (2026-09-21). `AccessCost` had only ever charged bus accesses, so every
  implied, RMW, branch-taken, DP and indexed penalty cycle was free and
  the CPU outran both the raster and the SPC; W14-24 and W14-28 were
  local patches over that. A per-opcode model (`cpu/cycles.rs`), rebuilt
  from a histogram of the SingleStepTests cycle lists the runner used to
  skip, now charges them, and the vector suite asserts
  `accesses + internal == cycles.len()` for all 5,080,000 cases. The
  math unit counts real CPU cycles (fullsnes: "clocked by the CPU
  Clock"), superseding both earlier credits. Census 1066/69/130 ->
  **1076/59/130**: fifteen up including three of the "deadlocked on its
  own driver" titles, five down and named (Zeo's budget edge, the three
  Pagemaster dumps' 49-second loader idle, Tommy Moe's residual
  handoff race). Two peterlemon and six undisbeliever goldens re-pinned
  after the capture instant shifted; frames dumped and looked at. W14-37
  stays held for a re-census on this base. Gate: workspace **2224
  passing / 0 failed / 43 ignored** (one wall-clock budget test flaked
  under the parallel run and passes 3/3 alone), clippy clean, arch OK.

- **W14-41 done, W14-40 blocked** (2026-09-21). The APU catch-up used
  to commit a whole SPC700 instruction whenever the CPU touched a port
  with any debt outstanding, so an instruction hardware would not have
  reached yet could clobber a handshake echo one call after the
  handoff. `catch_up_apu` now peeks the next opcode's minimum cost from
  the vector-verified table and defers it, carrying the debt, when the
  call cannot afford it. Census 1076/59/130 -> **1079/56/130** (Tommy
  Moe's Winter Extreme, International Tennis Tour, Rendering Ranger R2),
  none regressed. W14-40 re-decoded Pagemaster's loader by hand and
  corrected two earlier readings (a raster-IRQ trampoline on `$4211`
  keeps the WaitVBlank counter, and there is no BRK dispatcher); the
  ~1660-frame idle's trip count lives in a bank-`$A9` state machine and
  stays named. W14-37 is parked behind this ticket: its IPL cycle
  counts must be re-applied on the new handoff model. Gate: workspace
  **2226 passing / 0 failed / 43 ignored**, clippy clean, arch OK.

- **W14-37 re-applied, still BLOCKED** (2026-09-20, lane wt-w14-37). The
  pending Run/Store delay and the W14-39/41 catch-up edge stop turned
  out to be one model, not two: `pending` is an SPC-instruction-cost
  paid from `catch_up_apu`'s own budget, and `is_running()` already kept
  the loop in the boot-owns-the-machine branch for the whole delay, so
  `boot.rs`/`bus.rs`/`apu/mod.rs` needed zero logic changes to compose.
  Only two newer `apu_ports.rs` tests needed fixing (single-poll setup
  helpers and zero-delay-era debt budgets); fixed per the listing's own
  cycle accounting, not by changing the model. Gate green: rf-snes
  369/369, every named ignored oracle suite green including
  `singlestep_65816_vectors` (5.08M/5.08M) and the `rf_scroller_s`
  five-minute determinism replay. Census against the real ROM library,
  cross-checked against unmodified `main`: six of the seven titles the
  old pre-W14-39 branch traded away now match `main` exactly, but
  **Xardion (USA) regresses** — not deadlocked (renders real content by
  45.7M instructions per `title_probe`), just past `boot_census`'s
  600-frame cutoff, the same budget-edge shape already named for Power
  Rangers Zeo. One canary regressed, so status stays BLOCKED per this
  ticket's own gate. Full derivation and census table in
  `docs/TESTING.md`'s W14-37 subsection.

- **W14-42, W14-43, W14-37 done — the "APU deadlock" family was a black
  screen** (2026-09-21). Re-tracing the Quintet titles on the corrected
  timing base found their handshake completes; what kept the census
  blank was `$2130` CGWSEL's clip-to-black and prevent-math window
  modes 1 and 2 being swapped (fullsnes: 1 = outside the colour window,
  2 = inside), so a disabled colour window with mode 2 forced every
  main-screen pixel black. One swap, one corrected test, one new test.
  W14-43 made `$4200` read open bus (Shien's Revenge polls it) and
  refused Top Gear 3000's DSP-4 honestly by header checksum. W14-37's
  IPL boot-ROM cycle counts landed once the pending delay was shown to
  be paid from the same catch-up budget as W14-39/41's deferral — no
  logic change, two tests corrected. Census 1079/56/130 ->
  **1093/41/131**: fifteen up, Top Gear 3000 to refused, Xardion to a
  budget edge. W14-44 made the stitcher budget test best-of-five after
  two load flakes. Gate on the stacked tree: workspace **2232 passing /
  0 failed / 43 ignored**, clippy clean, arch OK.

- **W14-45..W14-49: the tail of the uniform bucket** (2026-09-21).
  W14-45 re-triaged the 41 titles left after the day's fixes: six slow
  boots past the 600-frame census budget, eleven APU handshakes in
  three sub-shapes, nine WAI parks, six pirate/beta header cases, the
  four Pagemaster dumps, five one-offs. W14-46 traced one title per APU
  sub-shape and blocked all three with chains (Urban Strike's stub
  leaves its code within sixty instructions; Battle Grand Prix's
  upload runs at ~304 bytes/frame and finishes; Phalanx never uploads,
  gated on a WRAM flag its NMI handler never sets); Blackthorne is the
  W7-08 S-DSP poller. W14-47 tried fullsnes's NMI enable-edge dispatch,
  found three shipped titles (The Terminator, Super Black Bass,
  Magical Drop II) that enable NMI against a stale vblank flag and
  would fire early, and reverted it with tests that pin the vblank-edge
  rule; a golden that had shifted one dot came back to its exact prior
  hash. W14-48 measured the handshake throughput and found Urban
  Strike's stub `TCALL 0`s through the boot ROM's vector slot; W14-49
  built a trap for that but moved no title and is held on a branch.
  Census stays **1093/41/131**; two census runs this evening reported
  load-induced timeouts (Donkey Kong Country 1/2, Star Trek, Super
  Buster Bros.) that all render in under two seconds idle — the
  census is only trustworthy on an otherwise idle machine.

- **Wave 18 — Super FX, five slices, and W7-08's four stages**
  (2026-09-22/23, D-014/D-015). W18-01 detected GSU carts from the
  header, mapped ROM/RAM/the register window per fullsnes and lifted
  the refusal (eleven archives left *refused*); W18-02 implemented the
  full opcode set pinned by hand-assembled programs; W18-03 the pixel
  cache, PLOT/RPIX and the bitmap RAM writeback; W18-04 the credit clock
  at 10.7/21.4 MHz, the 512-byte code cache and the ROM/RAM buffers.
  W18-04's accurate clock exposed a bug that three audits had missed:
  carts without an extended header parsed as 0 KiB of GSU RAM, so every
  SNES write into GSU RAM was dropped and Star Fox's decompressor read
  the vector table; fullsnes's "32 KiB for Starfox" default fixed all
  three dumps (first varied frame 155). W18-05 named the rest: Super
  Star Fox Weekend boots at frame 788 (past the census budget), Star Fox
  2's Classic Mini dump idles after eighteen clean GSU runs (a GSU2-only
  map quirk or a long menu wrapper), Vortex spins on a computed jump,
  the three Star Fox 2 betas fail header plausibility, and Tommy Moe's
  is not a GSU dump at all. SNES census over the wave: 1093/41/131 ->
  **1101/44/120** (nine GSU archives render; nothing regressed; the
  three new uniform rows are the named GSU titles). W7-08 landed the
  real Gaussian table, the BRR lost-sign wrap, the echo FIR read/write
  fixes and FLG's mute/soft-reset bits; blargg's spc_dsp6 stays at check
  0x0A with the arithmetic verified equal to fullsnes at the traced
  write. Also: W14-50 (NES mapper 18, 1226/6/49) and W14-51 (Final Fight
  2 / Battletoads boot at frames 6607/3520, named). Gate at the W18-04
  merge: workspace **2319 passing / 0 failed / 43 ignored** incl. the
  65816 vector suite, clippy clean, arch OK.

- **W14-52, W19-01, W19-02 — the refused bucket falls from 120 to 37**
  (2026-09-23). A header tally showed 74 of the 120 refused SNES
  archives were ordinary carts whose headers failed plausibility
  scoring, which real hardware never reads. W14-52 adds a fallback:
  when no header scores, try LoROM, HiROM and ExHiROM and accept the
  first whose reset vector lands in ROM on a plausible 65816 reset
  prologue; it also generalises W14-36's location-over-nibble rule to
  nibbles fullsnes never assigns. W19-01 models the OBC1 sprite
  controller over the cart's own SRAM (Metal Combat). W19-02 models the
  Cx4's register window, DMA ports and math tables per fullsnes, then
  stops honestly where the chapter stops: every command's algorithm is
  undocumented, so Mega Man X2/X3 boot with their SNES-side graphics
  only. Census 1101/44/120 -> **1169/59/37**: 83 archives left the
  refused bucket (68 render), none regressed. Merging the two chip lanes
  cost a round of brace repairs at their shared seams — recorded as a
  process trap. Gate: workspace **2362 passing / 0 failed / 43
  ignored**, clippy clean, arch OK.

- **W14-53, W19-03 — the refused bucket falls to 25** (2026-09-23).
  W14-53 printed the five retail carts' headers: all plain LoROM with a
  map-mode nibble naming SA-1, S-DD1 or ExHiROM that the chipset byte
  does not corroborate — mastering quirks, since hardware reads neither
  byte — so the winning header location now decides, and Contra III,
  Krusty's Super Fun House, The Duel and Space Football load. W19-03
  models the S-DD1's register window, bank selects and the decompressor
  fullsnes documents function by function (the 32-state context model,
  the Golomb decoder, the bitplane interleave modes), substituting a
  channel's A-bus reads when the chip is armed; Street Fighter Alpha 2
  loads to a uniform screen and its decompressed bytes stay unverified
  without a golden. The two lanes' overlapping rf-cart edits needed a
  semantic merge (corroboration now gates the S-DD1 arm, chipset $44
  accepted). Census 1169/59/37 -> **1180/60/25**, twelve up, none down.
  Gate: workspace **2391 passing / 0 failed / 43 ignored** incl. the
  65816 vector suite, clippy clean, arch OK.

- **W19-04, W14-55, W14-56 — the refused bucket falls to 24; a per-title
  diff catches a regression the totals hid** (2026-09-23). W19-04 models
  the ST010's register window, RAM and the one command fullsnes documents
  (00h); F1-ROC II renders, and commands 01h-08h stay named as
  undocumented rather than guessed. W14-55 keeps a corroborated chipset
  byte when the RESET-vector fallback fires (the Star Fox 2 betas are
  classified GSU again) and rejects a fallback vector that resolves into
  its own header block (The Lion King (Beta 3) loads as HiROM). The
  census after those two read 1181/59/25 — one up on paper — but the
  per-title diff showed Operation Thunderbolt (USA) (Beta) had gone from
  rendered to refused: its RESET vector is $FFE0, the four bytes fullsnes
  lists as "Zerofilled (or ID XBOO)" rather than a vector, and a real
  SEI/CLC/XCE/JML trampoline sits there. W14-56 narrows the rejection to
  the header fields and assigned vector slots. Census 1180/60/25 ->
  **1182/59/24**: F1-ROC II and The Lion King (Beta 3) up, nothing down.
  Gate at the W14-56 merge: workspace **2415 passing / 0 failed / 43
  ignored** incl. the 65816 vector suite, clippy clean, arch OK.

- **W14-57, W14-58, W14-59 — SNES refused falls to 13, NES refused to
  40; every remaining refusal is named** (2026-09-23). A per-archive
  dump of `Cartridge::load` errors over the SNES refused list showed nine
  carts dying on an implausible ROM/RAM size byte at a header location
  plausibility scoring had ACCEPTED (the fallback path already clamped
  those bytes; the scored path did not) and two on chipset $7F, a
  coprocessor nibble fullsnes never assigns. W14-57 clamps on the scored
  path and lets unassigned nibbles fall to no coprocessor; chips fullsnes
  names but this build lacks stay refused by name. On the NES side all
  49 refusals were unsupported mappers or NES 2.0 exponent-notation
  sizes. W14-58 adds TQROM (mapper 119) and mapper 47 by giving the
  push/materialize CHR design the half it lacked: `Mapper::chr_window_
  writeback` hands the PPU's CHR bytes back to the mapper before every
  re-materialize, and a per-1 KiB writable mask travels with the window
  so ROM pages ignore writes. W14-59 adds CPROM (13), UNROM 512 (30) and
  the exponent-multiplier decode. The two NES lanes, working blind to
  each other, built two write-back hooks; a third lane reconciled them
  onto W14-58's, and in doing so found CPROM's original fold dropped
  lower-half writes and that the two halves can alias one page. Census
  SNES 1182/59/24 -> **1192/60/13** (ten render, Picachu pirate loads
  uniform), NES 1226/6/49 -> **1234/7/40** (eight render, Magi Cube
  proto loads uniform), nothing down on either. What remains refused:
  SNES — five Super Game Boy carts (a GB core), Top Gear 3000 (DSP-4,
  undocumented), and dead, truncated or chip-only dumps; NES — forty
  archives on named mappers, mostly unlicensed multicarts and modern
  re-release boards, each its own ticket if ever wanted. Gate at the
  W14-58/59 merge: workspace **2439 passing / 0 failed / 43 ignored**
  incl. the 65816 vector suite, clippy clean, arch OK.

- **2026-10-06 — Brad's rulings recorded; W7-08 closed; W7-19 filed.**
  Brad, "fix both and complete", taking the recommended option each time.
  **D-017:** W7-08 closes on option (d). Criteria 2/3 are amended to what a
  sample-granular S-DSP can honestly claim (spc_timer gated; BRR
  sample-exact; spc_dsp6/spc_smp run to a real verdict; the synthetic
  audio-RMS oracle stands in for a reference recording). The cycle-accurate
  S-DSP is **W7-19**, blocked on a per-cycle schedule. **D-018:** GPL
  emulator source is not approved as a source of timing facts (reversible
  by Brad). **D-019:** W11-06 was already closed with eleven verified
  profiles, so VISION §5 is not amended. **D-020:** the `w14-49` branch is
  not merged; W14-49 was already closed as superseded by 9e55585b.
  **D-016**, the 2026-09-23 Super FX gating ruling, was cited in code and
  docs but never entered, which failed `validate-traceability` on main. It
  is now recorded retroactively. The APU handshake family the status review
  asked about had already been worked on main on 2026-09-28/29 (IPL data
  byte timing, W18-07 GSU vectors, KON latch), census **SNES 1233/19/13**. A
  session on a week-stale checkout re-derived the same IPL root cause
  independently; that duplicate is kept unmerged on branch `w14-apu-ipl`
  for reference.

- **W2-22 — NES save/load reproduces the next frame** (2026-10-06). The
  partly drawn scanline 0 (`Ppu::line_buffer`) was not in the save state.
  A frame ends after the instruction that crosses into scanline 0, so a
  few dots are already drawn when a state is taken. `PPU_` v4 carries them,
  with a v3 migration (the app's first registered migration); `HASH_KIND`
  becomes `full-v2`. This fixes Load State and rewind exactness: the
  ui/wave-17 known-reds pass with this fix applied. Gate: workspace **2459
  passing / 0 failed / 43 ignored**, clippy clean, arch OK, local-gate.sh.

- **Wave 20 — the play view tells the truth, then looks the part**
  (2026-10-06, branch `ui/wave-17`, `docs/design/UX_WAVE_20.md` and
  `docs/design/ENHANCEMENT_AUDIT.md`). Brad, "write all these down and
  build this out". W20-01..W20-22: scale mode/pixel shape/V-sync applied,
  shader picker on `ShaderChain`, menu pauses (pad Guide / Select+Start),
  fullscreen, Phosphor icons with a source-scanning glyph test, slot
  screenshots, transport moved to Debug, player settings copy + real audio
  device/latency/volume + Light theme, the audit's honesty fixes, Quick
  Menu, auto-hiding chrome, OSD cards, rewind (exact since W2-22),
  recording, performance/input overlays, peek as a wipe to the true
  original, loading fast-forward, player Enhancements panel, shader
  preview tiles + ambient glow, library Continue/shelves/chips, and a
  25-photo tour. Found and fixed on the way: launches opened paused, all
  three audio settings were never read, HD-pack art never reached the
  screen, peek only switched the camera, the 8:7 shape never painted.
  Open: W20-17's HUD separation and fog (compositor work). Gate: workspace
  **2509 passing / 0 failed / 43 ignored**, clippy clean (also with
  audio/gamepad/metalfx), arch OK, validators OK, docs-gate OK.

- **W20-17 closed — fog and the HUD reach the picture** (2026-10-06,
  branch `w20-17-fog`). The fog pass now draws over the live picture for
  a plane a profile's `[atmosphere]` names, under its own budget gate,
  and the fog row is available only when that can happen. A profile's
  `[camera.hud]` is pinned over the ultrawide view in Game-Aware (the
  first `SceneLayer::HudPinned` producer). Found on the way: no core emits
  `CoreSink::sub_scanline`, so the atmosphere detector cannot run live,
  and SNES colour math may not be drawn at all in live play (filed as a
  follow-up to verify). Limits are in ENHANCEMENT_AUDIT.md §2.
  Wave 20 is now complete. Gate: workspace **2514 passing / 0 failed / 43 ignored**, clippy clean, arch OK.

- **W14-63 — two SNES header misreads** (2026-10-06, branch
  `w14-63-headers`). Super Noah's Ark 3D (Piko) now renders like its
  (Unl) sibling; Porky Pig's 1994-05-24 beta is no longer refused as
  SPC7110 (it loads to a uniform screen, a bad dump). Two narrow,
  fullsnes-cited header rules; details in TESTING.md.

- **W7-20 — SNES games were shown in NES colours** (2026-10-07, branch
  `w7-20-snes-colour`). The renderer resolved every SNES pixel through
  the NES palette; measured on a commercial title, every pixel was wrong.
  **Every SNES screenshot, census row and by-eye check before this date
  was over NES-palette colours.** SNES lines now resolve through CGRAM
  latched per line, with INIDISP brightness and forced blank. Colour
  math (translucency) is still not drawn — next ticket. Gate: workspace
  **2520 passing / 0 failed / 43 ignored**, clippy clean, arch OK.

- **W7-21 — SNES colour math is drawn** (2026-10-07, branch
  `w7-21-colour-math`). W7-16's sub-screen channel had never been called,
  so translucency and colour-math fades were missing from every SNES
  game. The core now emits it and the renderer blends it, with four
  fullsnes rules fixed on the way (fixed-colour source, Div2 on
  transparent pixels, OBJ palettes 0-3, force-black). Gate: workspace
  **2526 passing / 0 failed / 43 ignored**, clippy clean, arch OK.

- **Fix — SNES ran at 200+ fps in an `audio` build** (2026-10-07, Brad
  playing). The SNES core emits no audio samples, and with a device open
  the core thread paced frames by the audio ring, which nothing filled,
  so it never waited. `AudioOut::is_clock` now also requires that the
  core has fed it; until then frames are paced by the wall clock. NES
  unaffected. **SNES audio output is not wired at all** (no
  `sink.audio` call in rf-snes) — the next ticket. Gate: workspace
  **2527 passing / 0 failed / 43 ignored**.

- **W7-22 — SNES games have sound** (2026-10-07, Brad playing). The S-DSP
  output now reaches `CoreSink::audio` as 48 kHz mono (stereo downmixed —
  recorded limit). Gate: workspace **2529 passing / 0 failed / 43
  ignored**.
- **W21-01..07 — the UI looks like the design** (2026-10-07, Brad: "the UI
  does not look updated to the style you designed"). Wave 20 had built the
  review's functions with egui defaults; Wave 21 adds the visual half
  (`docs/design/UX_WAVE_21.md`): condensed titles, elevation, scrim and
  motion tokens; a frameless Quick Menu over the blurred game with key
  hints; slot rename/delete/undo; Display controls with Apply to, bezel and
  plain shader names; Continue hero, grid by default, enhancement cards; a
  Settings sheet with search; the status line names the game, not a path.
  Gate: workspace **2542 passing / 0 failed**. Visuals UNVERIFIED (by eye:
  Brad).
- **W21-08..13 — launch follow-ups** (2026-10-07, Brad: "look at the game
  loading"; "render window ... exact size of the render so that there is
  no black boarders"). SNES shows the 224 lines it draws (no blank band);
  the play view has no panel margin (892-px window: 3x, was 2x); a
  "Starting…" card before the first frame; library pictures from play (10 s
  and on quit) instead of the boot frame; the library badge names no stale
  console and folders are not listed twice; the window fits the game when
  it starts (switch in Settings › Video); Esc in Settings no longer also
  opens the Quick Menu. Gate: workspace **2549 passing / 0 failed**.
- **W22-01..07 — enhancements the app explains itself** (2026-10-08, Brad:
  "this should be designed and show examples"; design approved with "go").
  Quick Menu › Enhancements opens with an Original / Enhanced / Game-Aware
  picker (the badge says "Original" for Accuracy), a strip saying whether
  this copy of the game has a profile, cards grouped by what they need with
  "Switch to …" on the card, a drag-to-compare picture, and a "What is
  this?" explainer with a diagram per feature; the badge's hover speaks
  plainly and a click opens Enhancements; a one-time tip per game. Gate:
  workspace **2559 passing / 0 failed**.
- **W22-08, W23-01..04 — resume and controls** (2026-10-08). Closing the
  Quick Menu always resumes a game it paused, and Space pauses/resumes.
  SNES games get their controller (they received no input before), with all
  twelve buttons on keyboard and pad and keyboard defaults; a Controls
  screen (Settings and Quick Menu) draws the pad with each binding, switches
  Keyboard/Controller and NES/SNES, and rebinds by click-then-press; the
  Quick Menu moves with the arrow keys and shows key hints. Gate: workspace
  **2568 passing / 0 failed**.
- 2026-10-08 — **W24-03..05 closed (profile builder).** The guided finder
  narrows work RAM by went up / went down / didn't change; each step
  (camera left/right, camera up/down, player position, lives) writes the
  player's own profile and re-matches at once; tour shots 40–42. Gate:
  workspace **2574 passing / 0 failed**.
- 2026-10-08 — **W25-01/02 closed (premade profiles).** The profile census
  plays a dump headlessly and finds its camera from the scroll register;
  44 new profiles for popular NES/SNES games, each camera verified in play
  against the No-Intro dump; Metroid's camera corrected to `$00FD`. Gate:
  workspace **2574 passing / 0 failed**, docs-gate green.
- 2026-10-08 — **W26-01/02 closed (items and franchise profiles).** 326 cited
  item rows (lives, health, positions, score, stage…) across 43 games, 194 of
  them watched in play on the dump; new profiles for Contra, Super C,
  Castlevania II/IV (verified cameras) and Zelda I/II, A Link to the Past,
  SMB2/3, Yoshi's Island, DKC, Kid Icarus and more (identity + items).
- 2026-10-08 — **SMB3 camera.** Brad's route (right, up, A on the World 1
  map) gets the census into 1-1; `$FD` matched 183/183 scrolling frames and
  SMB3's cited items were watched in play. Gate: workspace **2574 passing /
  0 failed**, docs-gate green.
- 2026-10-08 — **W27-01/02 closed (find the camera while you play).** The
  census's scoring is now `rf_enhance::camera_finder`, run on the core thread
  for any game without a profile camera; a card offers to save it. Items-on-
  screen design (W27-03) published for Brad's OK. Gate: workspace **2583
  passing / 0 failed**, docs-gate green.
- 2026-10-08 — **W27-03..05 closed (Game info on screen).** Quick Menu ›
  Game info lists a profile's items live and pins up to four as chips over
  the game; profile rows can say how a value reads (lives minus one, names,
  digits). Gate: workspace **2588 passing / 0 failed**, docs-gate green.
- 2026-10-08 — **W28-01 (docs).** Player guide in the doc site (getting
  started, controls, modes, game profiles, Game info) and a screenshot
  tour of 30 shots from `capture_tour.rs` (fixtures only, no commercial
  art); README refreshed; TESTING.md documents the profile census.
- 2026-10-08 — **v0.9.0 released (W28-02).** `scripts/release.sh v0.9.0`:
  migration drill pass over the 3 v0.1.0 fixtures; macOS (aarch64) only.
  Tagged on both remotes; GitHub release carries the packaged app with its
  profiles. Gate: workspace **2588 passing / 0 failed**, local gate 31/31.
- 2026-10-09 — **W29 closed (Linux, Windows, Vulkan).** Settings › Video ›
  Graphics chooses Vulkan, DirectX 12, Metal or OpenGL (Auto by default,
  falls back to Auto if the choice cannot start). `release.yml` builds and
  attaches Linux, Windows and macOS archives on a tag; the Windows and Linux
  builds are compiled by CI, not yet run on hardware. Gate: workspace
  **2591 passing / 0 failed**.
- **W30-01 — Super FX overclock** (2026-10-14). Enhanced-only row, 200-800%,
  Super FX cartridges only, profile cap `[overclock].superfx_max`. Star Fox
  GSU work 1.49x at 200%. Found while checking: Super FX 3D output does not
  draw correctly at 100% (Star Fox, Stunt Race FX) — ruling pending. Gate:
  workspace **2597 passing**.
- **W30-02 — HD Mode 7** (2026-10-14). 2-4x re-sampled Mode 7, optional 2x2
  supersampling and per-line perspective smoothing; 1x is pixel-identical.
  Also fixed: `mode7_seen` was only set by an event that needed it set, so
  the Mode 7 rows were unreachable in the app. Gate: workspace **2616 passing**.
- **W30-03 — Widescreen edges up to 32:9** (2026-10-15). Aspect picker
  16:9/21:9/32:9 (400/528/800 dots); the core widens from VRAM up to 512 and
  the margins beyond come from the current scene's stitched canvas (SNES
  stitcher now fed the widened layer's scroll), else VRAM, else black. Scene
  change drops canvas fill. Decoded-level fill is wired but unreachable until
  an SNES decoder exists. Gate: workspace **2628 passing**.
- **W30-04 — HD-2D lens and lighting** (2026-10-15). Enhanced-only row on any
  game with a GPU: bloom, tilt-shift, soft sprite shadows, day/night grade and
  rain/snow, each opt-in with a strength; one WGSL pass over the finished
  frame on the UI thread, behind its own budget gate, sending the core
  nothing (shadows share the sprite-layer extraction). About 1.8 ms/frame at
  256x224 and 4.6 ms at 1024x896 (release, Metal, all five on). "Follow my
  clock" reads local time through the `date` command, UTC where that fails.
  Gate: workspace **2657 passing**.
- **W30-05 — Diorama camera and upright billboards** (2026-10-15). Pitch
  20-80°, yaw ±30°, zoom 1-4x and "Follow the player" for Diorama walls (pitch
  offset/yaw/zoom for Mode 7 in 3D); cylindrical billboards, far-to-near
  sorting, default camera byte-identical to before. Found: the diorama view
  is mirrored left-right and billboards anchor at the sprite centre (W30-05b).
  Gate: workspace **2674 passing**.
- **W30-05b — Diorama no longer mirrored; sprites on their feet**
  (2026-10-15). The camera sat at -Z looking +Z, turning the view 180° (left
  on the right, top at the bottom) for Diorama walls and Mode 7 in 3D; it now
  sits at +Z. Billboards anchor at the sprite's feet and the Mode 7 sprite is
  centred. Re-pinned: diorama_golden and mode7_plane_golden ON_HASH. Gate:
  workspace **2679 passing**.
- **W30-07 — Run-ahead (1-2 frames)** (2026-10-15). A shadow machine loaded
  from a read-only snapshot runs 1-2 frames ahead and its picture is shown;
  the real machine is never written, so state, picture, frame count and audio
  are identical with it on (tested on NES and SNES). Skipped while stepping,
  tracing, watchpoints, fast-forward, captures, de-flicker or video
  recording. About 3.2 ms per frame extra at 2 frames (synthetic SNES).
  Gate: workspace **2685 passing**.
- **A Link to the Past profile stripped (D-021)** (2026-10-15). All 12 RAM
  rows cited the zelda3 decompilation; removed per Brad ("Strip and
  re-find"). Seven other profiles cite game disassemblies — reported, not
  stripped. Gate: rf-profiles 39 passing; profile validates.
- **W30-08 — CPU/SA-1 overclock with a speed governor; NES extra lines**
  (2026-10-15). Governed by default (adds speed only while the game ticks
  below its normal rate, never above; learned or profile target; hang guard;
  futility back-off), Fixed as advanced. Instructions touching the APU ports
  run unscaled, which cured Contra III's hang at 200%. ROM results: Super
  R-Type rises to 200% only in dips (one dip 44 -> 53 ticks/s); Gradius III
  no signal (stays 100%); Contra III and Kirby Super Star no slowdown removed
  with the idle signal — they need a profile `tick_counter`. Gate: workspace
  **2742 passing**.
- **Disassembly-cited profile rows stripped (D-021)** (2026-10-15). 52
  `memory_map` rows across SMB2, Super C, Contra, Castlevania II, Super Mario
  World, Mega Man 7 and Donkey Kong Country; observed camera tables kept. All
  seven validate.
- **W30-00 — Super FX 3D output fixed** (2026-10-15). Two GSU bugs, found by
  PC sampling and instruction traces against fullsnes: MOVES copied the wrong
  way (zeroing Star Fox's span lengths, so each fill ran 65536 pixels), and
  jumps applied after the whole delay-slot opcode instead of after its first
  byte (a delay-slot IWT read the wrong immediate). Star Fox and Stunt Race FX
  now draw their 3D; Star Fox's tick counter runs ~18/s (was ~3). Open:
  Yoshi's Island's intro text box shows striped bars.
- **W30-01c — Super FX overclock governed** (2026-10-15). Super FX row is
  Governed by default (Fixed advanced) through the CPU/SA-1 governor; Star Fox
  profile added with observed tick counter 7E15BD. Never ticks above normal in
  any run. Star Fox no-input: 43 -> 40 seconds below target (learned 60/s);
  Start pattern: 45 vs 46 (learned 30/s). 7E15BD runs ~60/s in attract scenes
  and 15-30/s in play, so a `target_tick_hz` for Star Fox would help. Gate:
  workspace **2744 passing**.
- **Profile re-find by observation (D-021)** (2026-10-15). Scripted headless
  play recovered rows with evidence notes: tick counters for Super Mario World
  (7E0014, also `[overclock]`), Mega Man 7 (7E0C46, also `[overclock]`), Super
  C (0x5B) and SMB2 (0x10); frame counters for A Link to the Past, Contra and
  Castlevania II; player x for Mega Man 7, SMB2 and Contra; SMW timer digits.
  Donkey Kong Country never reached play. Harness: tests/profile_refind.rs
  (`RF_REFIND_ROMS`).
- **W30-06 — Height painter, live-screen diorama and HD-2D preset**
  (2026-10-15). Profiles take `[heights]`; SNES Diorama walls rise live from the
  on-screen tilemap. Painter: Esc → Enhancements → "Paint tile heights…"
  (click paints, right/Alt-click clears, Pick, undo 20); "Save heights"
  writes the user's copy under `<config>/retroforge/profiles/snes/<slug>/`.
  "HD-2D look" card turns lens, Diorama and the tilted follow camera on
  together. Painter not yet tried on a real game. Gate: workspace **2774
  passing**.
- **W30-09 — Stereo SNES audio; selectable S-DSP interpolation** (2026-10-15).
  The app's audio chain is now stereo end to end (a ring of [L,R] frames, a
  2-channel resampler, per-channel filters); the SNES core hands it real
  stereo through `CoreSink::wants_stereo`/`audio_stereo`, while every other
  sink keeps the unchanged mono path. A presentation change: SNES output on a
  stereo device is now stereo by default (NES and mono devices unchanged).
  Enhanced-only "Smoother sound" row (Cubic/Linear/None) changes only the main
  mix; echo, OUTX, pitch modulation and saved state keep the hardware
  Gaussian. Gate: workspace **2787 passing**.
- **W30-10 — Star Fox polygon spike (report only)** (2026-10-15). Projected
  vertices are findable by observation: 6-byte records (x, y, ?) in GSU RAM
  0x0780-0x0A3F; 23% of intro vertex candidates and 15% in attract play match
  exactly vs 0-1.3% control. Face lists not found yet. Report:
  docs/research/W30-10-starfox-polygon-spike.md. No Phase B build.
- **W30-01d — Star Fox governor target** (2026-10-15). Profile pins
  `target_tick_hz = 30` (light 3D scenes hold 30/s at 100%; heavy flight
  15-20). Attract demo: seconds below 30 went 32 -> 22, never above.
- **W31-01 — Star Fox polygon map (research)** (2026-10-15). Vertex table at
  GSU RAM 0x07A2 (64 x 6-byte x, y, w; w = clip outcode + 5-bit depth-like
  byte); face lists are ROM records (tag 0x14, count, colour, normal, indices)
  read by GETB; per-polygon clipped corners at 0x0982 (count 0x0134).
  Rebuilt polygons match the GSU's pixels at 0.990 (intro, 418) and 0.995
  (play, 60) pixel IoU. A hi-res re-rasteriser is feasible. Report:
  docs/research/W31-01-starfox-polygon-map.md.
- **Fix: canvas snapshots no longer write to disk every time** (2026-10-15).
  Every `RequestCanvasSnapshot` persisted the whole stitched canvas
  (encode + atomic write); with widescreen edges (W30-03) requesting often and
  a busy OS file scanner, the core crawled to ~0.1 fps
  (widescreen_aspects failed after 600 s; now passes in 10 s). Persistence
  is throttled to once per 5 s. Also: hud_fits waited 600 UI steps with no
  sleep and failed 2 of 3 runs under load; now waits up to 30 s.
- **W31-02 — Super FX polygon-stream observer** (2026-10-15). Profile
  `[superfx_polygons]` (Star Fox filled in); rf-snes records each GSU render
  job as an ordered polygon/plot stream, zero cost when off, machine state
  identical on/off. 1x reference rasteriser vs the GSU's own pixels: 99.58%
  exact palette match, IoU 0.999 (intro, 6887 polygons) and 99.59% / 0.997
  (attract play, 2021 polygons). Gate: workspace **2806 passing**.
- **W31-03/W31-04 — Sharper Super FX 3D** (2026-10-15). Enhanced/Game-Aware
  row "Sharper Super FX 3D" (2-4x, default 3x) for games whose profile has
  `[superfx_polygons]` (Star Fox). The polygon stream is matched against the
  screen (position and colours from the frame itself, used only at >= 97%
  agreement), only 3D pixels are replaced, and silhouettes take the
  background colour so outer edges are smooth too. Star Fox: 250/250 intro and
  200/200 attract frames matched (mean 0.996); 1x composite byte-identical to
  the original on 900 composites; ~1 ms per frame at 3x. Also: the height
  painter's "needs a running game" test moved to its own binary (it raced
  `RETROFORGE_CONFIG_DIR`). Report: docs/research/W31-04-superfx-hd-proof.md.
  Gate: workspace **2823 passing**.
- **W31-07 — Widescreen margins from per-layer stitched canvases** (2026-10-16).
  One canvas per widened SNES background layer, each placed by its own
  scroll; holes never erase; unknown cells take the row's backdrop colour.
  Root cause of the old "repeated terrain" found and fixed: the accuracy
  bundle kept the first 256 dots of a widened (512) line, i.e. the left
  margin; `CoreSink::video_scanline_widened` now gives it the middle.
  Also hardened badge_and_tip, rewind_hotkey, lens_reaches_the_app for load.
- **W31-05 — Sharper Super FX 3D on the GPU** (2026-10-16). At 2-8x the
  captured polygon stream is redrawn as wgpu triangles (one WGSL shader:
  Metal on macOS, Vulkan/DX12 elsewhere) with MSAA "Edge smoothing" Off/4x/8x
  (default 4x; 8x falls back to 4x where the adapter lacks it, e.g. Metal
  here), blended by coverage over the background. 1x stays the CPU path and
  byte-identical; no GPU -> CPU fallback. Sawtooth edge gone; loose 1-px
  plotted lines stay stepped; corners remain on the game's whole-pixel grid
  (sub-pixel needs W31-06). Zoom: docs/screens/w30-w31/superfx-gpu-3x-msaa4-zoom.png.
  Release timing not yet measured (machine loaded). Gate: workspace **2836 passing**.
- **Fix: widescreen lines keep colour math** (2026-10-16). The SNES core
  sent the colour-math sub-screen only for 256-dot lines, so every widened
  line lost colour math (Super Mario World's sky and hills vanished, centre
  included). The sub-screen is now composed at the line's width with the same
  widen mask; hires lines are detected separately (both can be 512 wide).
  256-dot output unchanged. Gate: workspace **2824 passing**.
- **W33 — Stitching wave: per-layer canvas, scout, auto-discovery** (2026-10-18,
  W33-00..10 done). One canvas model (`rf-enhance::canvas`) for NES and SNES:
  sub-screen pixels and per-line registers in the bundle (0.008 ms/frame core,
  +0.5 ms UI compose, widescreen only), exact backdrop and per-scene palette
  tables (SMW 32:9: 191/191 backdrop rows exact), per-layer confidence 0-3
  (SMW YI1 BG1 100.000%, BG2 99.71%; SMB3 99.69%; 4-13 us per layer per
  frame), scene keys from `[[scene.level_id]]` with continuous edges
  (SceneTracker 116-176 us/frame), persistence v2 per (ROM, scene) with an
  instant second visit (SMW YI1 margins at live frame 17, 66.7 KB; SMB3
  34.3 KB, frame 5), a scout self-check and ladder (>= 99% merge, 95-99% slow,
  < 95% reject; SMB3 8 px refused, 4 px accepted), auto-discovery of scout
  settings ("Find scout settings for this game"; SMW 5120, SMB3 2816, MM2 2560
  px = 100% of the hand tables, Mega Man X 1024 px with no table), vertical
  and 8-way scouting (MM2 shaft 8 px refused, 4 px accepted, 94.9-95.5%). Also
  fixed: SNES save states now store `$212D` (TS), a NES stale-candidate bug that
  left NES scouts unmerged. W33-10 re-shot the tour on a cold cache (agreement:
  SMW 100.0%, SMB3 99.8%, MM2 98.7%, MMX 100.0%, shaft 95.5%; cells merged
  624,161 / 493,954 / 552,960 / 161,511 / 61,440), added the scout contact
  sheet, a user chapter (`docs/site/src/widescreen.md`) and
  `docs/research/W33-results.md` (all numbers; fps: SNES 32:9 costs about half
  the unpaced fps, NES none measurable; scout on its own thread). Open: the
  continuous live re-check and `Confidence.scout`; margins beyond what the
  game draws (doors, pipes, scroll locks) stay visited-only. Workspace at the
  last W33 merge: **3062 passing**.
- **W34 — HD-2D: automatic heights, light, widescreen Diorama** (2026-10-19,
  W34-00..10 done, incl. 02b / 03b / 06b). The Diorama now learns what is solid
  from play (no painting): tile grids on the frame (61 KB max, W34-01), player
  and orientation from OAM + pad (player named on >= 80 % of real-game frames,
  W34-02b), `HeightLearner` with a 0-3 confidence ladder and a 40 % guard
  (oracle on RF-Scroller: precision 1.00 / recall 0.80; SMW YI1 peak raised
  cells 183-267 -> 79, W34-03/03b), a side-view builder, learned-heights wiring
  and the "approximate, learned from play" badge (W34-04), depth + 4x MSAA +
  display-resolution render with a window-fit follow camera (W34-05), a sun
  from the time of day with a 1024^2/2048^2 PCF shadow map (W34-06), the lens
  over the 3D image (W34-06b), whole-level heights from the scout's canvas
  persisted per ROM and scene (SMW YI1: 662 solid blocks, 630 of them in
  scouted cells; second visit restores them with no play; stored: table 8.5 KB,
  scene heights 16.5 KB, camera call 113 B, W34-07), layer planes with
  parallax, a flat HUD and billboards (W34-08), and the widescreen Diorama at
  16:9 / 21:9 / 32:9 (W34-09, which also fixed the play rect at 21:9 / 32:9).
  Costs (M4 Max, release, machine shared): the pass at 1024x896 p50 / p95
  0.67 / 1.44 ms unlit, 0.84 / 1.45 ms with sun + shadow map; the readback
  poll fix (`gpu::wait_for_map`) took the pass from 3.0-3.9 ms p95 to about 1 ms
  and the lens at 1024x896 from 2.47 / 3.67 to 1.83 / 2.54 ms; whole-app gate at
  the 4x window SMW 1.6-1.9 p50 / 2.1-2.9 p95, ALttP 1.8-2.2 / 2.0-3.1, 32:9
  2.5 / 3.2-3.4 (D6's 3 ms met at p50, at p95 when the machine is not loaded);
  ten minutes of SMW at the 4x window 110.7 fps off / 104.9 on, RSS peak 509 MB.
  W34-10: `docs/screens/w34/` (flat vs HD-2D at morning / noon / dusk on SMW 4:3
  and 32:9, SMB3 and ALttP, contact sheet, README), user chapter
  `docs/site/src/hd2d.md`, `ENHANCEMENT_RUNTIME.md` section 8. Open: NES
  whole-level heights, 16x16 / hires / Mode 7, top-down margins from the
  canvas, atmosphere layers as fog, the HUD call is a heuristic, the follow
  camera can lose the player at a fresh level start (the 4:3 SMW tour set turns
  follow off). Workspace: **3266 passing**. Per-ticket numbers: `docs/design/HD2D_PLAN.md` "as built".
- **W35-01 — Diorama fixes** (2026-10-19, in progress, uncommitted). Audit of D1-D8
  (`HD2D_PLAN.md` "W35-01 as built"): D1 was not met at a level start (the
  follow zoom cropped Mario out until the detector named him); fixed with a zoom
  ramp (whole window until the player is tracked, then 24 frames to the chosen
  zoom). Plane edges past the picture: mirrored sideways, edge row repeated up
  and down, yaw capped where a very wide picture runs out of extension. D4
  atmosphere: a profile-pinned layer is never a plane and the fog pass runs over
  the 3D image (unit-tested; no game has an active pin). D6 measured: mesh 0.01 ms,
  so a vertex-buffer reuse has a small ceiling (upload not isolated, not built); 32:9 layered p50 2.3 / p95 2.7-3.0 ms; the
  36,330-frame SMW soak at 4x never tripped the gate (p95 2.2-3.9 ms). The canvas
  world axes restart at a non-continuous scene cut (the 32:9-on-at-the-map offset).
  Workspace: **3272 passing**.

- **W36-00 — Rebuild lab design** (2026-10-25). `docs/design/REBUILD_LAB.md` R1
  lands Brad's 2026-10-25 rulings: recipes rebuilt on the player's machine
  (D-024), reading exception for MIT/Apache recompilers with PolyForm and GPL
  docs-only or excluded (D-025), opt-in cloud AI naming amending NON_GOALS 6
  and 8 (D-026), Cranelift JIT approved (D-027). No Rust toolchain on players'
  machines: lifted code runs as pre-decoded blocks (W36-03), then on Cranelift (W36-12); Rust
  emission is a developer tool. New crate `rf-rebuild` (core layer) planned for
  W36-02. Tickets W36-01..W36-12 and phases B-E (W37..W40) in plan.json; SMB
  pilot first (the SMB + Duck Hunt cart, mapper 66), then SMW. Workspace: **3343 passing**.

- **W36-01 — Coverage recorder (NES)** (2026-10-25). Pay-for-use recorder in
  `NesCore::tick` (one `is_some` when off; `CoverageLog` in rf-core-api):
  executed PRG bytes by ROM offset (new `Mapper::prg_rom_offset` for nrom,
  cnrom, cprom, gxrom, uxrom, axrom, bnrom, mmc1, mmc3), RAM-executed code,
  JMP-indirect/RTS/RTI/BRK edges, Reset/NMI/IRQ entries; armed vs unarmed runs
  bit-identical, mode-invariant corpus green armed. SMB + Duck Hunt cart, 1-1
  (world/level 0/0 checked, Mario x 0x28 to 0x7e): 9,859 of 65,536 PRG bytes
  (15.0%), 323 indirect edges; opcode set equals an independent PC oracle.
  Bench (loaded machine): off within noise of base, on ~+9%. Debugger
  Coverage tab (unverified by eye). Workspace: **3363 passing** (two
  load-only flakes passed when rerun alone).

- **W36-02 — Code atlas** (2026-10-25). New core-layer crate `rf-rebuild`
  (rf-core-api only; in validate-arch CORE_CRATES and the determinism lint):
  ISA trait, worklist CFG builder with step budgets, superset decode, per-ROM
  cache `code-atlas-v1` (structure + FNV-1a byte hashes, no ROM bytes). The
  recorder now logs CPU-window-to-PRG snapshots so static JSR/JMP targets in
  unseen bytes resolve by bank. 6502 ISA in `rf-nes::rebuild` (lengths from
  trace.rs). SMB 1-1: 300 functions, 2,671 blocks, 8,324 instructions (4,675
  observed, 3,649 inferred), 8 unresolved static targets; every executed
  opcode is an atlas instruction start. Armed recorder cost after the
  snapshot change not re-measured. Workspace: **3396 passing**.

- **W36-03 — Block executor** (2026-10-25). `rf_rebuild::RebuildExec` maps
  every instruction to its atlas node by PRG offset and runs it through the
  core's own cycle-exact path (the interpreter with a map); no node means
  interpreter fallback; indirect landings are checked against recorded
  targets (misses counted, never acted on). Rebuild toggle (off by default)
  builds or loads `code-atlas-v1` off the UI thread and installs it on the core
  thread; counters in the debugger's Coverage tab. SMB + Duck Hunt, real play
  in 1-1, rebuilt vs plain compared every frame (CPU, WRAM, VRAM, OAM, palette,
  video+audio): identical; fallback 0.007%; a different input script hit 842
  inferred instructions and 1 dispatch miss, still identical. **Correction:**
  the W36-01/02 SMB scripts had recorded the attract demo (one Start only
  leaves the multicart menu); with a second Start, real-play 1-1 covers 11,078
  PRG bytes (16.9%) and the atlas has 305 functions. Semantic IR moves to
  W36-12. Workspace: **3408 passing**.

- **W36-04 — Lockstep checker** (2026-10-25). `rf_harness::lockstep::run`
  steps a rebuilt and a plain NES core on the same input and compares CPU
  state, cycles, WRAM, VRAM, CHR-RAM, OAM, palette, PRG-RAM and video/audio
  hashes every frame; on divergence it re-runs the frame instruction by
  instruction and writes a repro bundle (rf_state savestate before the frame,
  input tail, executor trace ring with atlas function ids, diffs, WRAM dumps;
  no ROM bytes). Injected WRAM and OAM pokes are caught at the right frame.
  SMB: all 32 levels (entered test-side by writing world/level RAM through the
  second Start) and 1-1 real play: 108,800 frames, 1.04 billion instructions,
  0 divergence, 0.0072% fallback, 0 dispatch misses, one atlas from 64
  recordings (389 functions, 25.3% of PRG). "Reached" means in play at frame
  600, not completed; several runs lost all lives, so part of those frames is
  game-over code. The all-levels test is `#[ignore]` (~12 min). Open: the
  bundle savestate is decoded but not yet loaded through the app's loader,
  and lockstep.rs copies save_state's REGION_TAGS table (fixed in W36-05 by
  adding rf-harness as a retroforge dev-dependency). The rebuild core-thread
  test now uses a per-process cache (plausible fix, cause unconfirmed).
  `memory_editor_writes_the_machine` (unchanged since before W36) timed out in
  2 of 6 full gates and never alone. Workspace: **3412 passing**.

- **W36-05 — Function hooks and recipes** (2026-10-25). Entry/exit events
  cross the push boundary (`CoreSink::function_event` with a `HookCtx`: regs,
  peek, ledgered poke); the Lua hook state lives on the core thread (mlua
  `send` stays off). Exit comes from a shadow call stack (calls and
  interrupts push their return; RTS/RTI to it pops; RTS tricks leave it).
  Atlas `code-atlas-v2` adds a shape hash (6502: 3-byte operands masked) so a
  recipe row matches a moved function; recipe TOML in rf-profiles, data types
  in rf-rebuild; `function_hooks` capability, pokes need `write_memory` and go
  through `WriteLedger`. SMB recipe (`profiles/nes/super-mario-bros/recipe.toml`)
  matches the NMI handler exactly; a lives poke hook at frame 700 is caught by
  the lockstep checker at frame 700 (`wram` $075A), a read-only Lua hook
  counted all 1,487 NMIs with zero divergence. retroforge now depends on
  rf-rebuild and dev-depends on rf-harness; a repro bundle loads through
  `save_state::apply_container`. The rebuild core-thread test's flake was the
  test not acknowledging frames (confirmed). Open for W36-06: no UI path loads
  hooks, run-ahead does not run hooks, hook writes are not yet in savestates.
  Workspace: **3444 passing** (code-atlas-v1 above is now v2).

- **W36-06 — SMB live enemies at 32:9, simulation** (2026-10-25). First
  Super Enhanced mod, as recipe-relative ROM patch rows (function by shape
  hash, offset, new value only) applied through the soft-patch session
  ("Patched: mod live-enemies", own savestates, off by default; Mods list in
  game settings). Sites found by watching the slot flags and reading our own
  disassembly of the player's ROM (docs/research/W36-06-live-enemies.md):
  activation lead 48 to 240 px, left/right cull about 72 to 255 px (one-byte
  limit: the outer ~45 px of each 300 px margin cannot hold an enemy). 1-1 real
  play: enemies deep in the margins on 600 right / 275 left frames mod-on, 0
  mod-off, and they keep moving. Slot pressure on 1-1, 1-2, 4-1: no spawn
  starvation (dense levels not measured). Mod off is bit-identical; lockstep
  on the patched image, 2,200 frames, zero divergence. Not drawn yet (W36-06b);
  mod UI not clicked through. Workspace: **3454 passing**.

- **W36-06b — Margin enemies drawn** (2026-10-25). With the live-enemies mod,
  an enemy deep in a 32:9 margin has its OAM hidden (Y pushed off; 0 wrapped
  of 1,570 slot-frames), so the margin is drawn by a shifted-camera redraw: a
  private copy of the patched machine restored two frames back with the camera
  moved one page toward the enemy, its drawn sprites near the slot kept and
  rasterised from its own pattern/palette into indexed pad strips on
  `FrameMsg`. 1,060 of 1,069 deep-margin frames drawn, none misplaced; the
  256-px picture unchanged (0 dots over 2,700 frames); run-ahead +1/+2 predict
  it exactly. Cost: 3.4-3.6 ms average, ~12.5 ms worst frame (M2 Max). Mod
  writes (patch rows, hook ledger) go into the PROF chunk on the live save path
  and the ledger restores on load; a write-capable hook turns run-ahead and the
  redraw off with a badge. Screenshot: docs/screens/w36/. Sprite priority is
  ignored; margin terrain still comes from the scout canvas. Workspace:
  **3469 passing**.

- **W36-07 — Interpolated 120 Hz (SMB)** (2026-10-25; D-028). Layer-level
  intermediate frames on the presentation path: frame N's background (from the
  bg-under capture) shifted per line by the fractional scroll delta (new
  per-line PPU scroll capture; camera RAM lags the picture by a frame), sprites
  moved by their picture-measured delta, grouped by recipe object slots; HUD
  bands found from scroll evidence stay fixed; refusals repeat the frame.
  SMB 1-1: 91.3% of 1,999 pairs interpolated (steady running 91.6%; the rest is
  palette cycling, refused by design); ~186 us per intermediate. "Smoother
  motion" setting, NES only, off by default, absent from Accuracy Mode, labelled
  with the one-frame delay. Passes through when widescreen or other layers are
  on (W37-06). Screens in docs/screens/w36/. Workspace: **3489 passing**.

- **W36-08 — SNES recorder and 65816 atlas** (2026-10-25). The SNES core
  records bank, PC and width mode (emulation plus the four M/X native modes)
  per executed instruction with ROM offsets through LoROM/HiROM mapping;
  armed vs unarmed bit-identical (3,836 SMW frames). The 65816 ISA decodes by
  mode, tracks REP/SEP widths statically and stops at XCE/PLP unless the
  recording saw the code run; atlas nodes are (offset, mode), format 3,
  cache `code-atlas-v3` (NES too). SMW Yoshi's Island 1 (1,533 level frames):
  770 functions, 30,112 instructions (12,190 observed), 62 unresolved static
  targets; every executed opcode is an atlas instruction start at its width.
  Hashes ignore width (W36-10 recipes add entry mode). Workspace: **3523
  passing**.

- **W36-08b — SNES executor and lockstep; SMW pilot** (2026-10-25). The
  executor dispatches on (ROM offset, width mode) with fallbacks counted by
  reason (width mismatch, no node, work RAM, other); hooks follow JSR/JSL and
  RTS/RTL returns on 24 bits. Lockstep is generic over a machine trait; the
  SNES side compares registers, cycles, WRAM, VRAM, OAM, CGRAM, SRAM, APU and
  PPU state and video/audio hashes every frame. SMW Yoshi's Island 1, two
  different scripts (5,069 and 5,188 frames): zero divergence; fallback 0.46%
  and 0.29%, all work-RAM code; 0 width mismatches. The Rebuild toggle builds
  the 65816 atlas in the app (tested on a synthetic LoROM, not SMW through the
  GUI). SA-1/S-DD1 bank switching not covered. Workspace: **3537 passing**.

- **W36-06c — Margin scenery under live enemies** (2026-10-25, from Brad's
  look at the W36-06b capture). Cause: with the mod on, the kept-alive first
  Goomba killed the scout's walking player before the camera moved, so the
  scout never mapped 1-1. Mod sessions now build the scout plan with the
  recipe's object-slot flags held at 0. In-app capture at 32:9: ground, hills,
  blocks and the pipe in the margins, enemies drawn over them (0 non-enemy
  margin dots changed). Limits: the walk-only scout stops at the first pipe, so
  the right margin past it is sky (W37-03); the left margin is play history.
  Workspace: **3539 passing**.

- **W36-09 — Understand pass and opt-in AI naming** (2026-10-26). An observed
  frame run attributes every CPU-bus access to its atlas function (normal path
  unchanged; observed runs end bit-identical to plain runs on SMB and SMW). A
  rules namer (21 hardware rules: reset, nmi, read_controllers, oam_dma,
  vram_upload, sound_update, palette_upload, wait_for_vblank, ...) named 25 SMB
  and 29 SMW functions from long scripts. Opt-in Claude naming (D-026, off by
  default, default model claude-opus-5-5) sends behaviour facts only; a payload
  audit on real requests found no ROM bytes, hashes or code. No live API call
  made yet. Names export as recipe rows and are inert (lockstep green with all
  names hooked). "Name functions" in the Coverage tab (not rendered by eye).
  Workspace: **3580 passing**.

- **W36-10 — ROM hacks** (2026-10-26). SMW recipe
  (`profiles/snes/super-mario-world/recipe.toml`, 29 function rows with entry
  mode, 11 RAM rows); SNES rows match on (shape hash, mode). Five SMW Central
  hacks (downloaded with Brad's OK, applied in memory, nothing committed):
  Super Skyler World, Return to Dinosaur Land, Kaizo Mario World, A Simple
  Story, Brutal Mario Demo 7. All reach a level and run rebuilt in lockstep with
  zero divergence (fallback 0.22-0.50%, all work-RAM code); recipe rows matched
  15-27 of 29; the NMI hook count equals the real NMI count where the row
  matched. Twin nmi/irq stubs now match only at their address hint, so moved
  copies go unmatched (W38-00 to disambiguate by vector kind). Workspace:
  **3584 passing**.

- **W36-11 — Public guide** (2026-10-26). `docs/site/src/rebuild.md` ("Rebuild
  mode: how it works"), linked from the book's summary: what ships vs what is
  built locally, turning it on, the lockstep checker, hooks, mods, naming, the
  opt-in Claude naming (facts only), limits, and the clean-room rules
  (D-024..D-028). Docs-only; docs-gate OK; no code changed since the
  3584-passing gate.

- **W36-12 — 6502 IR, IR interpreter, Rust dev emitter, Amdahl bench**
  (2026-10-26). Measured ceiling: on a flat bus the CPU work is 5.7-6.5% of a
  real frame (SMB 6.3%), so any tier that keeps the per-cycle device stream can
  gain at most ~1.07x. The IR (explicit bus cycles, ALU ops, flags; 236
  opcodes lowered, 20 interpreted) runs inside run_cycled and matches exactly:
  nes6502 vectors 2,555,578 of 2,560,000 (the 4,422 LXA cases fail identically
  on the interpreter), nestest 8,991/8,991, all 32 SMB levels in lockstep with
  zero divergence. It is 12-15% slower than the interpreter. The Rust emitter
  output for RF-Scroller compiles. Cranelift (W36-12b) awaits Brad's call
  (park / build / scheduler instead). Workspace: **3596 passing**.

- **W37-00 — Input-movie import** (2026-10-26). Parsers for .fm2, .bk2,
  .lsmv and .smv (rf-harness, robust to truncation and garbage) and a replay
  harness with the coverage recorder armed. Four TASVideos movies (downloaded
  with Brad's OK, not committed): none replays to its end. SMB warpless and
  warps desync at movie frames 1,016 and 4,955 (the multicart's SMB is not
  byte-identical to the movie's ROM); SMW warps (lsnes, same ROM hash as ours)
  drifts by frame 4,618-5,980 and the Snes9x 96-exit movie by 5,209-17,978,
  a core timing finding carried to W37-00b. Coverage still grew: SMB 25.3% to
  27.3% of PRG (412 functions), SMW 4.9% to 6.1% (813). The acceptance line
  "replays to the end" is not met. Workspace: **3621 passing**.

- **W37-06 — Smoother motion, generic** (2026-10-26). Layers carry RGB so a
  cycling palette entry (SMB's question blocks) interpolates in frame N's
  colours; widescreen interpolates (margins and live-enemy strips move with the
  scroll); a SNES path captures per-dot layer/priority and per-row registers
  presentation-only and re-stacks layers by mode priority, HUD layers fixed.
  SMB 1-1: 98.9% of pairs interpolated (steady 100%, was 91.6%); SMB at 32:9:
  100%; SMW Yoshi's Island 1 steady play 100% (fades, mosaic, mode 7, windows,
  mid-line writes are refused and repeat the frame). Cost 0.24-1.0 ms per
  intermediate. Workspace: **3644 passing**.

- **W37-05 — Savestate fuzz driver** (2026-10-26). `rf_harness::fuzz`:
  seeded, replayable, novelty-guided episodes from savestates (idle, held
  directions, mashing, pause, menus), crash-safe (jams, stalls, frozen CPUs,
  panics counted; none occurred). SMB, 5-minute budget over a 32-level plus
  movie baseline: 27.31% to 28.19% of PRG (+572 bytes), 412 to 418 functions;
  new code in title/demo, pause, game over, dying and life-lost paths.
  Workspace: **3650 passing**.

- **W38-00 — Recipe format v1** (2026-10-26). Grades on every row (observed /
  candidate / confirmed; candidate rows never drive patches or write-capable
  hooks), entry kinds on function rows (the atlas now tells NMI, IRQ, Reset and
  BRK targets apart; atlas format v4), `[[object_table]]` and `[[tile]]`
  sections (parsed, not yet consumed), legacy files load with defaulted grades.
  On the five hacks: nmi matching unchanged and now correct (RDL and A Simple
  Story edited their NMI stub); unmatched rows classified removed / not
  reached / changed. Workspace: **3658 passing**.

- **W38-01 — Data-region finder** (2026-10-26). Reconstructs ROM data reads
  from the W36-09 observation log, follows values from ROM into RAM pointers,
  and classifies pointer tables, streams, graphics and element tables; a
  level-switch experiment confirms only what tracks the level. SMB (32 forced
  levels): two level pointer tables and 50 level streams confirmed. SMW (4
  levels reached; no RAM level select works): three level-tracking pointer
  tables and 9 streams confirmed. Rows written as `[[data_region]]` recipe facts
  (offsets and sizes only). Cranelift parked (D-029). Workspace: **3675
  passing**.

- **W37-01 — Generic rebuild tier** (2026-10-26, D-029). Rebuild turns on
  for any NES or SNES ROM with no cache or recording: a vectors-only atlas
  (SMB 62 functions, SMW 30) installs first, the recorder stays armed, and grown
  atlases are built off the core thread and swapped in at frame boundaries
  (only if they rest on at least as much recorded code). Cache stores the atlas
  and the merged recording per ROM. Builds: SMW 16-19 ms, 4 MB carts ~130 ms.
  Cold starts in lockstep, zero divergence: SMB 1-1 (12 swaps), 32 levels x 2
  (96 swaps), SMW YI1 two scripts; SMW fallback falls from 99% in the first
  epoch to under 1%. Workspace: **3688 passing**.

- **W37-02 — Generic tier across the library** (2026-10-26). All 23 NES
  mappers report PRG ROM offsets. Census: 463 ROMs (200 NES, 200 SNES, all 39
  SNES coprocessor carts, 24 extra NES boards) cold in lockstep for 600 frames:
  0 panics, 0 divergences; fallback medians NES 2.9%, SNES 21.7% (mostly
  unseen code at boot). Fixed: Super FX holding the ROM bus no longer counts
  main-CPU fetches as ROM; the static SNES map places Super FX windows and
  leaves S-DD1 switched banks and LoROM $70-$7D unresolved; SA-1 maps nothing
  statically (falls back). Atlas format and cache bumped to v5. Workspace:
  **3696 passing** (a status-coalescing race in the naming core-thread test
  fixed).

- **W37-03 — Rebuild switch and card** (2026-10-26). "Rebuild" in Quick Menu
  › Enhancements for every NES/SNES game (Enhanced and Game-Aware only; off by
  default, saved per game). The card shows coverage, map size, tier mix
  (observed / inferred / plain emulator, with fallback reasons) and
  verification ("not checked", "checked: N frames", "diverged", "proven"); any
  text saying "rebuilt" must carry tier mix and verification (unit-tested). A
  per-ROM verification record (`rebuild-verify-v1`) backs the Proven badge:
  36,000 lockstep frames over 2+ runs with zero divergence (SMB shows Proven).
  App-path census: 194 of 194 openable games show the same first screen with
  Rebuild on; 6 NES children crashed in the sweep only (W37-03c). Workspace:
  **3710 passing**.
- **W37-03c — Census crashes** (2026-10-26). The crashes were the test
  harness, not the app: egui_kittest's `Harness::run` panics after 4 steps if
  the UI is still repainting, and the home screen's "Scanning your ROM
  folders…" spinner keeps repainting while a scan is in flight on a loaded
  machine (seen on Rally Bike with Rebuild off; the link to the original six
  is inferred). The census child now settles with `run_steps(4)`, captures
  every child's stderr with `RUST_BACKTRACE=1`, and a regression test pins the
  `run()` panic. Full census: NES 95/95 and SNES 99/99 openable games
  identical with Rebuild on, 0 crashed. Other home-screen tests that call
  `harness.run()` could hit the same panic under load (not changed).
- **W37-04 — Shadow-core lockstep during play** (2026-10-27). While Rebuild
  is on and the game is not proven, a plain core runs beside the player's on
  the core thread with the same input and is compared every frame (registers,
  memories, device state; not picture or sound). A difference re-runs the
  frame with the harness's fine pass, demotes the executing function to the
  plain emulator in that frame (persisted per ROM as `rebuild-demoted`, keyed
  by entry), saves a repro bundle and records the divergence, so Proven is
  lost. A proven game starts no shadow; a write hook or mod suspends the check
  ("not checked: mod active"). Cost (release, M2 Max, loaded): SMB 1.86 →
  3.56 ms/frame, SMW 6.85 → 13.31 ms/frame (1.9x, still under 16.6 ms).
  The cache lock is held only around I/O, never across an atlas build.
  rf-harness is now a runtime dependency of the app. Workspace: **3720
  passing**; `w35_16_margin_toggle` timed out once under load in the gate
  (10 s frame wait, does not use Rebuild) and passes alone 3/3.
- **W37-07 — Savestates and rewind across tiers** (2026-10-27). Loading a
  state (or rewinding) while Rebuild is on drops in-flight frames and events,
  clears the trace and runs the first block on the interpreter before
  re-entering the atlas (`RebuildStats::fallback_after_load`), so a state
  saved on any tier loads on any tier. NES and SNES 16-combo matrices
  (save tier × load tier × rewind) restore byte-identical, except one SNES
  S-DSP voice byte the savestate misses with Rebuild off too: ticketed as
  W37-07b. Workspace: **3726 passing**; `memory_editor_writes_the_machine`
  failed once under load (pre-existing flake) and passes alone 3/3.
- **W37-07b — SNES APU access tallies leak across a load** (2026-10-27).
  The suspected missing S-DSP byte was not a savestate gap: the APU's
  per-instruction tallies (`ram_accesses`, `io_accesses`, `intra_ticks`)
  are not saved, and a fresh core's power-on leaves two I/O accesses
  charged, so the first instruction after a load ran the DSP two cycles
  short. `Apu::load` now clears them. Regression test in
  `tests/apu.rs`; the W37-07 SMW matrix now compares the APU region too.
  Workspace: **3728 passing**, gate green.
- **Small known bugs** (2026-10-27, Brad: "work through everything left").
  **SNES colour math on hires lines**: hires and pseudo-hires lines sent no
  sub-screen, so math never reached a 512-dot line; each half-dot now gets
  its own entry (`Ppu::hires_sub_pixels`, fullsnes "Hires and Pseudo 3-Layer
  Math"; the sub half-dot's one-dot flag lag is not modelled). The app's
  frame buffer is 256 wide and keeps only the first 256 half-dots of a hires
  line, so hires games are not shown whole in the app (open, not changed
  here). **Compare/peek "original" keeps colour math**: the bundle keeps the
  sub-screen while the original may be shown (`SetCompareCapture`) and
  `original_rgba_with_math` blends it (the de-flicker rebuild path still
  resolves without math). **Esc in Settings**: not reproducible on main
  (fixed by W21-13); regression cases added for Quick Menu › Settings and a
  focused search box. **RF-Scroller**: the profile's loading wait at $C000 is
  empty ROM (CODE ends at $91D6), so it never runs; noted in the profile.
  **Windows/Linux**: `cargo clippy --workspace --all-targets -D warnings`
  clean in a Linux container (aarch64 Debian, rust 1.94) and for
  `x86_64-pc-windows-gnu` (mingw) after gating rf-cache's Unix-symlink tests;
  built, not run. **Yoshi's Island text box (open)**: not a stall, the story
  pages advance ($0118 = 7, sub-state $11B8 cycles). The box's BG3 tilemap is
  DMA'd from GSU RAM $70:5800 (frame 297, 00:B570) and holds tiles
  $1A1-$1A9 / $1B1-$1B9 repeated three times across 24 columns, and those
  tiles hold the $0130 fill that $7C00-$7FFF is cleared with, not glyphs;
  the per-frame glyph uploads go to $7E80+ (tile $1D0+). So the GSU program
  that builds the text-box tilemap is the suspect. No reference emulator
  runs headless here (Mesen needs a window server). Workspace: **3728 passing**; `scout::tests::an_accepted_scout_remembers_its_rung_...` (NES, 30 s bound) failed under load twice and passes alone.
- **W39-07 — Shader presets** (2026-10-28). Named presets are chains of
  first-party shader stages with clamped values (`shader_preset.rs`): five
  first-party ones (Consumer CRT, PVM, Sharp LCD, Smooth upscaler, Smoothed
  CRT) and player presets saved from the current tuning. Saved through the
  existing shader setting as `preset:<id>`, so per-game layering is
  unchanged; presentation only, the same with Rebuild on or off. By-eye pass
  over a synthetic test card recorded (all five). Quick Menu preview tiles
  still list single shaders only. Workspace: **3734 passing**;
  `ui_smoke` (load-time budget) and `w36_05_hooks` failed under load in
  the gate and pass alone.
- **W38-03 — Collision-table finder** (2026-10-28). `rf_rebuild::collision`
  watches RAM loads that walk the level buffer near the player and classifies
  tile ids by what the player did on the frames they were read (stopped
  falling = solid; stops a fall but read while rising = one-way; slow-swim
  run = water). SMB: one collision site (ROM 0x641b) over the $0502-$068F
  buffer; solid ids 0x12-0x13 (floor) and 0x1f (wall), still thin (6 of 384
  cells mid-1-1). SMW: the Map16 reader at 0x74d3; solid ids 0x00, 0x74,
  0x79; lower-ranked sites noisy. Water and real one-way cases not exercised
  in either run. The hand-painted height-map comparison was dropped at
  Brad's call (2026-10-28): no painted map exists for SMB or SMW; the
  comparator is unit-tested and picks up a profile's `[heights]` if one
  appears. Workspace: **3737 passing**; `ui_smoke` (load-time budget), a
  scout test and `w36_05_hooks` failed under load and pass alone
  (`w36_05_hooks` also failed once alone with the Mac loaded: Lua NMI count
  52 vs 59, worth a look).
- **W38-02 — Object-table finder** (2026-10-28). `rf_rebuild::objtable`
  scores RAM bytes as sprite x positions (with a constant offset, evidence
  only when the implied position moves), groups them into strided chains,
  derives y / x_hi / y_hi / state / kind, masks the OAM-mirror page and
  measures the sprite-to-RAM lag; the harness samples RAM right after the
  OAM upload ($4014 DMA / SNES DMA to $2104). SMB: base $0E, 3 slots, 1700
  of 1856 live slot-frames match OAM (91.6%), lag 0. SMW: base $7E003E,
  8 of 12 slots, 272 of 289 (94.1%), lag 1. Both graded Candidate; matching
  allows +-2 px. Not every frame as the ticket asked: misses are mostly
  flipped / star-killed enemies drawn at other offsets; exact match and full
  slot counts are W38-02b. The gate caught an i8 overflow in the binding
  check (debug panic, false match in release), fixed in e80070a; rf-rebuild
  and rf-harness rerun 292/292 after it. Workspace: **3755 passing**.
- **W39-00 — Plugin surface** (2026-10-28). `plugin.toml` declares
  `kind = "logic" | "fact" | "render"` (`rf_plugin_sdk::surface`), with
  capabilities limited per kind. Logic plugins see `rf.mode()` and must do
  nothing unless Enhanced; `enable` refuses one without an Original-mode
  proof from shadow lockstep (>= 30 frames, no divergence). Fact plugins merge
  rows through `rf_rebuild::merge_facts` (clamped to Candidate, never demote
  trusted rows, `[[patch]]` refused); render plugins turn recipe facts into
  overlay draws. Samples in `plugins/samples/` (made-up engine). The sample
  logic plugin runs 60 Original-mode frames clean; with its mode check removed
  it diverges at frame 1 and is refused. App-shell wiring of the proof at
  enable time is not done. Workspace: **3767 passing**.
- **W39-03 — Baked level geometry** (2026-10-28). `rf_enhance::baked`
  bakes each screen into a cell grid (Unknown / Open / Solid / OneWay, with
  source and height) plus merged extruded wall quads; collision-fact id
  ranges decide first, painted heights fill screens without rules, unseen
  cells stay Unknown. One rf-cache entry per ROM sha256 beside the scout
  scene entries (zstd, CRC, bounded decode, ids and counts only). SMW: 3
  rule ranges from the W38-03 finder, 39 solid/one-way cells, 48 quads,
  368 bytes, reloads equal. Zelda bakes empty (no collision recipe or
  painted heights yet) and the scout canvas is not yet wired into the ROM
  runs: both are W39-03b. Workspace: **3771 passing**, gate green.
- **W39-02 — Object-aware Diorama** (2026-10-28). `rf_renderer::diorama_objects`
  gives each object class (player, enemy, projectile, pickup, scenery) its
  own lift, depth bias and shadow; Unknown and Enemy keep the W34 numbers, so
  with no recipe the output is bit-identical (tested for the top-down,
  oriented and side builders). `rf_enhance::object_roles` maps recipe object
  slots to roles as plain data. Original mode unchanged (palette pass bytes
  identical before and after a classed render). Contact sheet:
  `docs/screens/w39/contact-sheet.png` (synthetic scene). The app shell does
  not yet feed recipe classes in. Workspace: **3787 passing**, gate green.
- **W39-06 — Local AI HD asset pass** (2026-10-28). `rf_ai::hd_pass` upscales
  each unique tile once (keyed by indexed pixels plus palette); tiles of one
  recipe object are composed and upscaled together so seams match, and a
  shared tile takes the lowest object id. The set is one rf-cache entry per
  ROM + model + settings (`rf_cache::hd_assets`). `rf_renderer::hd_tiles`
  draws by hash lookup only; per-ROM toggle, off by default, and off means no
  lookup and no model call. Tests use a stub upscaler; no model is wired in
  and the app shell does not yet run the pass. Note: `rf_ai::pack::settings_hash`
  hashes keys but not values (pre-existing). Workspace: **3803 passing**,
  gate green.
- **W40-02 — Local naming model** (2026-10-28). `rf_ai::local::LocalProvider`
  talks to an OpenAI-compatible server on loopback only (default LM Studio
  at `http://localhost:1234/v1`, `qwen/qwen3-8b`) with the cloud backend's
  prompt, schema and output filtering; `localhttp.rs` is a std-only client
  that refuses non-loopback hosts. Proposals are sourced `ai:local:<model>`
  and graded candidate. Names stay labels: the atlas bytes and recipe
  resolution are identical with naming off, cloud or local. A real run
  against LM Studio named three synthetic functions offline in 2.45 s. The
  `[ai_naming] backend` setting and its UI are not wired into the shell yet
  (they are since W44-08).
  Workspace: **3800 passing** before main's W39-02/W39-06 merge; after it,
  the rf-ai lib conflict (module list) was resolved and rf-ai rerun 99/99.
- **W40-03 — SA-1 lifting** (2026-10-28). The SA-1's 65816 is recorded and
  executed as a second core: own coverage log and observed-only atlas
  (`CACHE_ASSET_SA1`), fetches through the SA-1's live bank map, I-RAM and
  BW-RAM code counted as RAM fallback, reset/NMI/IRQ entries noted. SNES
  lockstep now compares SA-1 registers, I-RAM and BW-RAM. Kirby's Dream
  Land 3 on the generic tier, both CPUs lifted: zero divergence over two
  play scripts (3420 and 3452 frames; S-CPU ~39 M and SA-1 ~122 M
  instructions observed). SA-1 interrupts covered only by a synthetic test
  (Kirby 3 polls). Super Mario RPG not run: the menu script stalls on a
  static screen. Workspace: **3823 passing**, gate green.
- **W39-04 — HD-2D render plugin** (2026-10-28). `rf_renderer::hd2d` composes
  the Diorama pieces from plain data: extruded walls from a baked depth
  lattice, sprite clusters as billboards classed by plugin markers (per-class
  lift and shadow), tilted and yawed camera with optional sun shadows, and a
  screen-space tilt-shift depth-of-field band centred on the player's feet.
  `plugins/hd2d` (kind render; read_memory and draw_overlay only) marks the
  player and object-table slots from recipe rows. SMW Yoshi's Island 1 demo
  (ROM-gated) bakes 16x175 cells and 78 wall quads and renders frames
  (kept out of git); Original mode identical over 5069 frames with HD-2D on
  vs off, and over 180 frames on the synthetic fixture. Tour screenshots
  (synthetic): `docs/screens/w39/hd2d-*.png`. Known rough edges: SMW wall
  layout is a heuristic fit of the level buffer, slopes render as blocks,
  only the player is classed (SMW recipe has no object table yet).
  Workspace: **3841 passing**, gate green.
- **W38-04 — Widescreen checklist finders** (2026-10-28).
  `rf_rebuild::widescreen` watches immediate-operand compares/adds near
  object-x and camera reads and ranks candidates (activation, despawn,
  edge test, camera clamp, position trigger, HUD anchor) with a 0-100 score;
  the harness tries each with a wider constant under lockstep, then a group
  trial with leave-one-out, and keeps only those whose first divergence is
  off-screen object state. SMB: 60 candidates; the three W36-06 bytes found
  without hints plus a new keeper (0x41e2); group reach right +205 px, left
  +442 px. SMW: 60 candidates, 8 tried, no keeper yet (W38-04b, with HUD
  trials). Rows live in `profiles/*/recipe-widescreen.toml` overlays.
  Workspace: **3850 passing**, gate green.
- **W39-05 — Temporal upscaling** (2026-10-28). The HD-2D / Diorama pass
  renders at a lower internal size with Halton(2,3) jitter, and a G-buffer
  pass writes depth and motion vectors. A temporal upscaler produces
  5120x2880: MetalFX temporal on macOS (`--features metalfx`, via wgpu hal
  interop) or a portable WGSL fallback (3x3 Gaussian sample, reprojected
  history clamped to the colour box). From 1707x960, edge error against
  native 5K is 12.66 (portable) and 11.0 (MetalFX) vs 13.22 bilinear; zero
  black holes, stable static frames. Contact sheet (synthetic):
  `docs/screens/w39/temporal-upscale-sheet.png`. Also fixed: the spatial
  MetalFX scaler held two `as_hal` guards at once (debug panic). Settings
  wiring of `MetalFxSetting::Temporal` is not done. Workspace: **3875
  passing**, gate green.
- **W38-05 — Engine recipe: Zelda 1** (2026-10-28).
  `profiles/nes/legend-of-zelda/recipe.toml`, every row sourced `observed:`
  or `rule:` (a rows test rejects community-map provenance): the NMI as the
  per-frame tick (13 926 of 13 930 watched writes inside it), player and
  actor movers, scroll step, screen-index writers, 23 rule-named functions
  (29 rows, all match the atlas), RAM player x/y, screen index, scroll x,
  a 5-slot actor table (graded observed) and 61 candidate data regions.
  Lockstep: 2800 frames (registration, first cave, four directions), zero
  divergence on the interpreter and IR tiers with all 29 hooks live; at the
  NMI exit Link's position equals end-of-frame position in 99.95% of 2070
  frames. Widescreen: 14 candidates tried, no keepers; Zelda screen-flips,
  so constant-widening cannot measure reach. Neighbour-screen margins are
  W38-05b. Workspace: **3865 passing**, gate green.
- **W38-09 — ROM-hack gate** (2026-10-28). `w38_09_hack_gate` applies 20
  Lunar Magic SMW hacks in memory to Brad's own SMW (nothing written), boots
  each on the rebuilt tier from a generic drive and runs lockstep: 20/20
  boot with zero divergence, 19 reach a level (hack 03 stays at its title,
  22.5% interpreter fallback; others 0.01-1.5%). The SMW recipe matches 9
  to 23 of its 29 functions per hack, almost all exact, with no per-hack
  work. Live margins not applied: SMW has no keeper widescreen rows yet
  (W38-04b); 7 or 2 of the 11 candidate rows match exactly per hack and
  would go live once promoted. Workspace: **3875 passing**, gate green.
- **W37-00b — TAS movie desync** (2026-10-28, movie-desync thread; merged by
  the Rebuild lab thread after a merge test on current main). Diffed
  against a black-box reference emulator (run only, never read) and fixed
  three timing faults: the HLE SPC IPL echoed uploaded bytes a loop late
  (SMW now boots on the reference's frame), the S-CPU lacked WRAM refresh
  (40 master cycles per line; it ran ~2.9% fast), and NES movie buttons
  switched at our frame boundary instead of vblank. The SMB warps movie now
  reaches the 8-4 ending; warpless reaches 4-2. Open: SMW diverges at
  frame 1 326 (overworld load one frame early; lead is the SPC clock, 21 vs
  ~20.95 master cycles per SPC cycle, unchecked) and SMB warpless gains a
  lag frame at plan frame 28 322. Details: `docs/research/W37-00-movie-import.md`.
  Workspace: **3879 passing** on the merge with main, gate green.
- **W38-02b — Object-table finder, exact match** (2026-10-28). A slot-frame
  now matches only at an exact offset the slot is seen to draw at (learned
  per slot; rare slots borrow the table's), each slot picks this or the
  previous capture's RAM, slots are claimed on match evidence with a
  displaced-position control, an x high byte is fitted when wraps are rare,
  and never-drawn states and transition frames are excluded and counted.
  SMB: 7221 of 7239 live slot-frames (99.75%), 7 slots, Observed. SMW: 784
  of 791 (99.12%), 8 slots, Observed. Zelda: actor table x $70 / y $84,
  97.18%, 5 slots, Candidate (no state byte). Not every frame: the remaining
  misses are itemised in the tests (SMB's 18 all in one slot). Full slot
  counts were not reached: SMW slots 1-4, 8, 10, 11 are never live in these
  runs. Workspace: **3884 passing**, gate green.
- **W38-04b — Widescreen keepers on SMW, HUD trials** (2026-10-28). SMW was
  observed over 30 309 frames in three power-on runs (two movies plus a
  patrol script; 33 level entries), with 190 object state flips up and 183
  down (W38-04 had 5 and 5). 16 single candidates, a group and 4 adc/cmp
  window pairs were trialed under lockstep in parallel. One keeper: the
  16-bit window pair at 0xa459 / 0xa45c widened by 0x80, first divergence an
  off-screen state byte at frame 2260 with OAM and camera identical. It is
  marginal (19 px more left reach; the picture differs from frame 2267). The
  other 40 trial lines print their reason (16 changed the picture or camera,
  13 never diverged, 10 kept nothing farther out, 2 touched an on-screen
  object). HUD anchors: SMB's sprite-0 x table byte 0xfce kept on a state
  check (no patch row: it is a table byte outside any function); SMW's HUD is
  BG3 tiles, so there is no sprite anchor to trial. Workspace: **3888
  passing**, gate green.
- **W38-05b — Zelda margins from neighbouring screens** (2026-10-28).
  `rf_enhance::screen_margins` holds a learned atlas of overworld screens
  (grid index = row*16 + col; +-1 sideways, +-16 vertically) and lays the
  +-1 and +-2 neighbours beside the live screen at 32:9; an agreement check
  gates out caves, which reuse the overworld index. The atlas is learned by
  observation on a scratch core (never the live one): a test-side RAM write
  puts Link at an edge, the game's own loader brings in the next screen, and
  a frontier explorer walks the hops that work. 33 of 128 screens learned
  (85 of 334 hops; walled edges need items); unknown neighbours fall back to
  the VRAM margin. Live-frame agreement 1.000 over 121 frames; frame and RAM
  hashes identical with margins on and off. The shell does not hold an atlas
  yet. Workspace: **3894 passing**, gate green.
- **W38-06 — Engine recipe: Super Metroid** (2026-10-28).
  `profiles/snes/super-metroid/recipe.toml`, regenerated byte-identically
  from the committed generator: 1513-function atlas, 477 rule-named rows (all
  match), player x/y words found by a 16-bit motion match against OAM, every
  NMI-entry row hooked (the NMI is entered in several decode modes), 93
  candidate data regions. Lockstep over 27 182 frames (Ceres only: the escape
  fails and the script ends back at the Ceres start, corrected 2026-10-28): zero divergence plain and with 477 hooks; tick fires 26 991
  times; position at the tick equals end of frame in 99.79% of 15 402 play
  frames. No widescreen keepers and no enemy table: this stretch has no
  roaming enemies (0 state flips); one camera-clamp candidate tried. Margins
  are W38-06b (enemy-rich rooms). Workspace: **3898 passing**, gate green.
- **W38-08 — Engine recipes: Mega Man 2 and Mega Man X** (2026-10-28).
  Mega Man 2: `profiles/nes/mega-man-2/recipe.toml` by observation over
  19 203 frames (forest and conveyor stages): a 32-slot object table (x lo
  $0460 with the player in slot 0, x hi $0440, y $04A0, state $0400) found
  by a walker plus period finder, camera $1F/$20, and NMI entry as the
  no-latency tick (final player position there in 99.99% of 8045 frames).
  Lockstep zero divergence over 10 311 frames plain and hooked. 16 widescreen
  candidates tried, 0 keepers (31 state flips). Mega Man X: hooks (NMI rows
  told apart by decode mode; 9867 of 9868 NMIs hooked) and lockstep only
  (9868 frames, zero divergence); no object table was found, so no
  widescreen trials and no verified tick point. Margins for both: approach
  pending Brad. Workspace: **3902 passing**, gate green.
- **W38-07 — Engine recipe: Castlevania** (2026-10-28).
  `profiles/nes/castlevania/recipe.toml`, regenerated from the committed
  generator: NMI as the per-frame tick (36 567 of 36 569 watched writes inside
  it, entry and exit hooks), player x $40 and scroll $FD/$FF observed, player y
  and the actor table candidate (the object-table finder assumes world-space x;
  Castlevania stores positions relative to the camera). Lockstep over 21 312
  frames: zero divergence plain and hooked; position at the tick exit equals
  end of frame in 100% of 20 902 frames. Widescreen: 20 candidates and 18 HUD
  anchors tried, no keepers (about 305 state flips). Margins: approach pending
  Brad. Workspace: **3904 passing**, gate green.
- **W40-01 — Recipe hub** (2026-10-28). Moderation rule written first and
  approved by Brad (D-031): facts-only submissions, no ROM bytes, patches,
  disassembly or community-map provenance, incoming rows clamped to
  candidate, patch rows refereed by shadow lockstep on a maintainer-chosen
  replay. `scripts/recipe-hub/validate-submission.py` (ACCEPT / REJECT /
  HOLD for patch rows) and the referee checklist
  `docs/design/RECIPE_HUB_REVIEW.md`; samples use a made-up engine. The
  first real external acceptance waits for a submitter. W38-06b parked: the
  Super Metroid script never leaves Ceres; D-032 (presentation margins)
  makes its keeper search moot. Workspace: **3904 passing**, gate green.
- **W38-11 — Presentation margins, learned from play** (2026-10-28, D-032).
  `rf_enhance::presentation_margins` stitches the background seen so far at
  the recipe camera (`LearnedWorld`, reset on scene change), remembers each
  object-table slot's last-seen sprite (`ObjectMemory`, with a check of
  whether the table's x is world or camera-relative) and falls back to
  sprites last seen leaving the view. The middle 256 columns are the core's
  picture exactly. In the app: a "Margins: learned from play" option with an
  aspect picker, available for games with a recipe, in Enhanced or Game-Aware
  mode only; the core is only peeked. ROM-gated runs on SMW (7856 frames),
  Super Metroid (15 791, Ceres only, level only), Castlevania (2960) and
  Mega Man 2 (3641): accuracy frames and WRAM identical on every frame with
  margins on. The margin behind the player fills with the level; the side not
  yet reached stays black. Objects are weak: SMW has no object table in its
  recipe (last-seen sprites only), Castlevania's candidate table does not line
  up with sprites, Mega Man 2's is read camera-relative. No recipe has a
  vertical camera row yet. Workspace: **3924 passing**, gate green.
- **W39-01 — No-latency interpolation for recipe games** (2026-10-28).
  When a recipe is loaded, each SNES frame carries a tick verdict from the
  recipe's camera and player rows (`rf_enhance::extrapolation`): the newest
  frame is shown at once and the in-between display frame is extrapolated
  forward from it at the velocity just observed, instead of interpolating
  between the last two frames. A scene cut, teleport or sharp velocity change
  refuses extrapolation for that tick (the frame repeats). SMW: the first
  changed Mario sprite after a Right press shows one arrival earlier than
  W37-06's delayed path; pictures, all 128 KiB of WRAM and the frame count
  are identical with it on or off over 900 frames; extrapolated frames have
  36.5% of the wrong dots of repeating the current frame (3000 frames). Tick
  facts are read at the frame boundary, not at the NMI hook (plain-core
  sessions have no hook host). NES keeps the delayed path; SMW's recipe has no
  object table yet. Workspace: **3943 passing**, gate green.
- **W39-03b — Zelda stage set and canvas footprint** (2026-10-28).
  `rf_rebuild::walkability` classifies tile ids by a walk probe on a scratch
  core: Link is placed beside a cell and pushed; no advance means solid. Zelda
  gives 6 candidate solid rows (added to its recipe; the tree border is solid
  in ~67% of its cells, grass and bushes ambiguous). Over the W38-05b learned
  screens the Zelda stage set bakes 33 screens, 7982 body cells and 504 wall
  quads, 3009 bytes cached and reloaded equal. `baked::bake_canvas` takes the
  grid from the canvas footprint (`visited_cells`) instead of an assumed
  screen width. The SMW ROM bake is untested end to end: its menu script no
  longer reaches a level after the W37-00b timing fixes (W37-00c).
  Workspace: **3948 passing**, gate green.
- **W37-00c — SMW test scripts after the timing fixes** (2026-10-28). The
  W37-00b SNES timing fixes moved SMW's state changes by 1-3 frames, so
  frame-timed menu scripts in the ROM-gated tests stopped reaching a level
  (bisected: w38_03_collision_smw passes at a3d332c^1, fails at a3d332c). A
  shared closed-loop drive (`crates/rf-harness/tests/smw_drive`, and the
  `@smw-to-level` script token in the app tests) now waits on the observed
  game mode ($7E0100) with a frame cap. Every SMW ROM test the shift broke
  passes again (collision, object tables, widescreen, baked geometry, HD-2D,
  atlas, lockstep, mode gate, interpolation and others). Still red and not
  caused by the shift: `w30_screens` (ALttP scout shot, W37-00d),
  `w37_04_shadow_cost` (W37-04b), `w36_10_smw_recipe` (generator vs W38-01
  rows). Running the SMW bake end to end exposed W39-03c (0 solid cells).
  Workspace: **3948 passing**, gate green.
- **W39-03c — SMW baked geometry** (2026-10-28). The SMW bake took the level
  buffer's base from a stray run of reads far below the buffer, so no rule id
  landed on a footprint cell. It now picks the base by an observed alignment
  search (the cell under Mario's feet is a rule-solid body; 0x7ec800 wins with
  1962 of 2613 in-level frames). Over the 53x14-cell canvas footprint: 188
  cells judged, 39 solid or one-way, 40 wall quads, cached and reloaded equal.
  Workspace: **3948 passing**, gate green.
- **W37-04b — Shadow lockstep divergence on SMW** (2026-10-28). The live
  shadow reported one SMW divergence at frame 17: only the S-DSP `cycle`
  counter differed, so the rebuilt tier was not at fault. `Apu::reset` fetched
  the SPC700 reset vector through the counted bus, leaving two I/O accesses
  charged to the first instruction; a fresh core ran the DSP two cycles short
  while the shadow (built by a state restore, which W37-07b clears) did not.
  Reset now clears the tallies; a regression test that fails without the fix
  steps a fresh APU and its save/load round trip alike. `w37_04_shadow_cost`
  passes (SMW shadow on 15.92 ms/frame vs 7.90 off). Workspace: **3949
  passing**, gate green.
- **W37-00d — ALttP scout shot after the W37-00b timing shift** (2026-10-28).
  The scout's PlayerMove trials poked the player word at the frame boundary.
  After W37-00b's refresh stall, ALttP copies Link's x to a previous-position
  word about 40 instructions after that boundary and scrolls by the
  difference, so a boundary poke was taken into the copy and the camera never
  moved (confirmed by poking at instruction K: 50..600 follows, 0..32 and
  800+ do not; the game never restores the word). New
  `EmuStepper::latch_and_advance_frame_poking` writes the pokes 128
  instructions into the frame; `Scout::step` uses it. Generic, no game
  address. `w30_screens` passes in full; SMW/NES/vertical scout suites pass.
  `w32_09_scout_nes::walk_confidence` fails on main too (no `Scout::step`
  involved). Workspace: **3949 passing**, gate green.

2026-10-27 W41-00..06 done — cheats and RetroAchievements (D-030 amends
  NON_GOALS 14; D-033 rcheevos). `rf-cheats` parses NES/SNES Game Genie,
  Pro Action Replay and raw codes; the cores answer CPU ROM reads with
  Game Genie overrides (`EmulatorCore::set_rom_overrides`, compare
  honoured, max 16); the Game settings Cheats section stores codes per
  game, off by default, writes RAM codes before every frame (ledgered,
  ids in `PROF`) and pauses the Rebuild lab while a ROM code is on.
  `rf-achievements` vendors rcheevos v12.5.0 (cc, hand-written FFI with
  a C layout probe); the core thread owns the session, a ureq worker does
  HTTP, only the token is stored (0600), one table enforces hardcore.
  Unlock toasts and a Quick Menu Achievements panel. RA accepts hardcore
  only from approved emulators: approval is Brad's request to RAdmin.
  Unverified: the real retroachievements.org server, SNES end to end,
  Super FX/CX4/OBC1 cart RAM. Known rcheevos 12.5.0 unload crash worked
  around (vendor/rcheevos/VENDORED.md).

2026-10-28 W37-03b done — scout reach past the first SMB pipe. Cause: the walker
  gave up at the first pipe because its margin (measured from where the pass
  began) was already filled, so it never sidestepped; and it could not jump.
  `sidestep_pad` gains a jump stage for passes along X (8 jumps, A held 32
  frames, fresh press each), taken at once when the margin is filled or a jump
  has worked before. The NES finder takes no start gate from the stack page
  (`ScoutFinder::set_no_gate`, $0100-$01FF; it had named $01F7). SMB 1-1 at
  32:9 in the app: 61,237 to 206,748 scouted cells, right margin 7,490 to
  14,467 scenery dots; headless `w37_03b_scout_reach` 579 to 1,274 px.
  Scout regression set (SMW, SMB3, MM2, MMX, Super Metroid, Castlevania,
  ALttP, Zelda 1) identical before and after. Movie-route scouting not done
  (docs/design/REBUILD_LAB.md, W37-03b).
- **W37-00e — SMB3 walk_confidence after the W37-00b timing shift** (2026-10-29).
  `SMB3_TO_LEVEL` still reaches 1-1 (screenshots); the walker's open-loop hop
  cycle now lands Mario on the first pipe's piranha plant, the scroll freezes,
  and at the level exit `m.frames()` is `None`. The hop cycle gets a
  documented offset (`WALK_PHASE = 6`; phases 0..60 swept, only 6 survives 900
  frames). A tuned constant, not closed-loop: nothing observable short of
  sprite recognition shows the plant. The bare `expect` now says Mario died or
  the level ended. `w32_09_scout_nes` 14/14; walk agreement 99.886% over 853
  frames. Workspace: **3951 passing**, gate green.
- **W38-12 — SMW recipe regeneration agrees again** (2026-10-29). W38-01
  spliced 167 `[[data_region]]` rows into the SMW recipe's marked block; the
  W36-10 generator never writes data regions, so its compare failed and its
  write path would have dropped them. The W36-10 test now compares only the
  sections its generator owns (W38-01's test owns the region rows), and its
  write path copies the marker block back. Checked: running the write path
  against the ROM leaves `recipe.toml` byte-identical. `w36_10_smw_recipe`
  and `w38_01_data_regions_smw` pass. Workspace: **3951 passing**, gate green.
- **W38-10 — Recipe RAM maps to and from cheats and RetroAchievements**
  (2026-10-29). New `rf_debugger::ram_exchange`: recipe RAM rows export to raw
  RAM cheat codes (re-parsed by `rf_cheats::parse`) and to RA memory refs
  (`0xH/0x/0xW/0xX`, via the new `rf_achievements::ra_address`, the inverse of
  `translate_with`), and import back; round trips are lossless for address,
  width, value and name on NES and SNES (WRAM $7E/$7F, LoROM/HiROM/SA-1 cart
  RAM). Imported rows are always candidates with `imported:` provenance, and
  `RamMeaning::is_hub_eligible()` keeps them off the hub (D-031). New
  `rf_debugger::cheat_search`: RAM search by snapshot and filter, hits become
  `observed: cheat search` candidate rows. Library and tests only; no
  debugger panel yet. Documented losses: cheat compare bytes, mirrored
  addresses fold, non-plain RA refs refused. Workspace: **4059 passing**,
  gate green.
- **W43-02** (2026-12-29): a SNES hi-res line reaches the app whole. The
  core sends it through its own sink call; the frame buffer keeps the
  console-size picture (each pair of half-dots averaged) and a doubled one
  that weaves both fields of an interlaced screen, which the app shows
  whenever a frame has such a line. Also fixed on the way: the sub screen
  of a hi-res line came from the row below, and every SNES sprite was drawn
  one row too high. Checked dot for dot against Mesen on six interlaced
  test programs (0 dots differ) and by eye on 15 games. `$213F` bit 7 is
  the field. Workspace: **4109 passing**, gate green.
- **W43-01** (2026-12-30): five gaps in the SNES core that caused most of the
  wrong pictures: manual pad reads, tile map and tile bases latched per line,
  `$2138`/`$213B`, the `$2115` address translation, the OAM address reload.
  `PPU_` states are at v6 with migrations; states of 12 games made with
  0.10.0 load and play on.
- **W43-03** (2026-12-30): SNES games that stood still. Interrupts, DMA and
  HDMA pauses, the WRAM refresh, flag reads and the controller read fall on
  the master cycle where the console has them; the sound chip runs at the
  speed measured on consoles; the CX4 runs its cartridge's own program.
- **W43-04** (2026-12-30): what was still wrong after that: rows drawn from
  the memory as the beam finds it, offset-per-tile, sprite limits, HDMA
  switched on mid-frame, the S-DD1, sample ends and noise. Mosaic lines stay
  out of the level map, and the coverage recorder sees the reset entry again.
  A frame step sends its own rows only: a DMA into the next picture had cut
  43% of Star Fox's frames in the app.
- **W43-05** (2026-12-30): `snes_library_check` plays a folder of games here
  and in a reference emulator and lists what differs. 804 US releases were
  compared; the 123 over the limit were looked at one by one and none is
  garbled or stands still. What is not covered is listed in docs/TESTING.md.
- **W43-06** (2026-12-30): outdated dependencies updated. wasmtime goes from
  47 to 36, the long-term line that still gets fixes and builds with Rust
  1.94. Workspace after all of W43: **4180 passing**, gate green.
- **W43-09** (2026-12-30): a note with pitch 0 holds its first sample, which
  gives Williams Arcade's Greatest Hits its sound; OUTX is no longer half its
  value. Found by the first comparison of sound with the reference, 846
  retail SNES files.
- **W43-10** (2026-12-30): small LoROM cartridges have their save RAM in both
  halves of its banks. PGA Tour Golf keeps its title music.
- **W43-11** (2026-12-30): notes start, fade and end on the same sample as in
  the reference, and the sound filter rounds and overflows like the console's,
  measured with a cartridge made for it. Workspace: **4188 passing**, gate
  green.
- **W44-01** (2027-01-01): `app.rs` and `core_thread.rs` are split into
  modules, text moved by script. 20,915 lines become 3,258 and 5,430 become
  2,670.
- **W44-02** (2027-01-01): the Cheats page finds a cheat. Type the number the
  game shows, play, type it again, switch on the place that is left. Numbers
  kept one lower or as decimal digits count too. Proven on the lives of Super
  Mario World.
- **W44-03** (2027-01-01): "Margins: learned from play" works for games that
  flip from screen to screen. In The Legend of Zelda the screens that were
  visited stand beside the picture, also after a restart.
- **W44-04** (2027-01-01): Super Mario World's recipe names its object list,
  found by watching the work RAM and the sprites.
- **W44-10** (2027-01-01): the same recipe names the running level's blocks
  and which of the 512 kinds hold Mario, found by dropping him on each one. A
  real-game test does it again and compares.
- **W44-05, W44-06** (2027-01-02): the side-view 3D scene is drawn from the
  remembered level and not from one finished picture, so the ground fills a
  32:9 picture wherever the level is known, and objects stand and cast
  shadows where the recipe says. Three widescreen faults that were in v0.11.0
  are fixed on the way: a level played again lay 512 dots too far right,
  windows stood one margin off, and the world map had streaks at its sides.
- **W44-07** (2027-01-02): the HD-2D look keeps the player sharp and the
  distance soft, gives blocks and pipes real sides, and draws up to 5K
  (Settings, Video, 3D view sharpness).
- **W44-08** (2027-01-02): Settings, Online offers a naming model on this
  computer beside the online service. Any address that is not this computer's
  is refused before anything is sent. Tested with a stand-in server.
- **W44-09** (2027-01-02): a switch moves the parts of a flat status bar to
  the edges of a wide picture, in Super Mario World, A Link to the Past,
  Super Metroid and The Legend of Zelda. Off by default.
- **W43-08** (2027-01-02): the scout finder names Super Metroid's `$0998 = 8`
  first again, and the other seven games keep their gates. A 14-frame fade
  had written off 3,394 frames of play (docs/TESTING.md).
