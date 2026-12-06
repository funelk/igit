# iGit architecture and UI overview

This is the maintained guide to the current implementation, rather than a design proposal or dated audit. It describes modern interactive mode; synchronous and legacy adapters are called out separately. The short source-level guide lives at the top of [lib.rs](../src/lib.rs).

## UI anatomy and terminology

```text
Status page — illustrative Tree view
+-----------------------------------------------------------------------+
| #1 Changes (2)                                      Group title        |
|   v src/                                           Directory Item     |
|     > M main.rs                                    File Item          |
|     > ? new.rs                                     Untracked Item     |
| #2 Staged changes (1)                                                  |
|   > M Cargo.toml                                                       |
| #3 Stashes (0)                                                         |
| #4 Graph (10)                                      Inline Graph       |
|   * a1b2c3d  main  Update parser                                      |
| ...                                                                   |
| --------------------------------------------------------------------- |
| $ git ...                                          Command Feedback   |
+-----------------------------------------------------------------------+
| Space Stage  d Discard ...                      branch / status        |
+-----------------------------------------------------------------------+
  Footer Bar: contextual actions on the left, repository/status on the right
```

The sketch shows logical areas, not fixed coordinates. Group titles stay in the viewport through the sticky projection as the document scrolls; there is no separate bottom group-tabs bar. The Footer Bar remains outside the document. Command Feedback appears only when needed and, in modern mode, occupies at most one third of the available content height and at most eight rows. Earlier feedback may be omitted from display without discarding the captured result.

| Term | Meaning | Implementation owner |
|---|---|---|
| Page | One navigable content instance on the page stack | PageViewModel |
| Group | A top-level logical section, such as Changes or Branches | Content model and group descriptors |
| Document | Materialized, flattened presentation tree with indexes | page::Document |
| Item | One logical node; may span several rendered rows | view_model::document::Item |
| Footer Bar | Contextual action hints, mode indicator and repository/status caption | ui::footer_bar |
| Command Panel | Prefix choices, such as View, Group and Commands | ui::command_panel + ui::interaction_panel |
| Workflow Panel | An operation's actions, arguments and captured target details | PendingMenu + WorkflowPanelState + ui::workflow_panel |
| Help Panel | Help content with its own navigation | ui::help_panel |
| Prompt / Picker | Text entry / candidate selection | prompt / picker state and UI adapters |
| Command Feedback | Running command, result output, error or informational message | CmdLog + ui::cmd_log |

Command, Workflow and Help panels are overlays above the Footer Bar. Workflow arguments belong to the workflow rather than a second independently managed arguments panel. Available hints come from bindings and target capabilities; their exact contents vary with selection, loading state and configuration.

Common default entry points are `v s` Status, `v r` Refs, `v g` Graph, `v t` Tree and `v l` List for supported file groups. `Tab` changes groups, left/right collapse or expand, and `/` starts search. In active search, `n` repeats forward relative to the original search direction, `N`/Shift+N reverses it, and Esc clears it. Bare queries follow rendered tree names; queries containing `/` also match repository-relative paths. Search covers loaded presentation data, not an exhaustive repository content index.

The authoritative shortcut list is [default_config.toml](../src/config/default_config.toml); user configuration can override defaults. Prefix/help panels and contextual hints expose the effective bindings. Do not maintain a duplicate exhaustive keymap here.

## Layers and module ownership

| Layer | Modules | Responsibility |
|---|---|---|
| Startup | main.rs, lib.rs, cli.rs, config.rs | Parse configuration/arguments, open the repository and start the application |
| Command model | ops/command.rs, ops/command/* | Shared Op/Menu identities, arguments, key grammar and binding interpretation; no ViewModel/Application dependency |
| Operation handlers | ops.rs, ops/* | Interpret an identified Op against its target, define operation arguments/labels and implement user actions |
| Application | application.rs, application/* | Compose and dispatch handlers, own prompts/confirmation and lifecycle, navigate pages, project command metadata and manage pending writes |
| Repository | repository.rs, repository/* | Own repository-session capabilities, query/write lifecycles, data values, Git and filesystem adapters |
| Presentation models | view_model.rs, view_model/* | Own TUI/page state, query consumption, data-to-Item projection, document interaction and immutable command presentation |
| Syntax and style | view_model/syntax.rs, view_model/syntax/*, config/style.rs | Prepare styled source spans from repository diff values; share pure style values with models and terminal adapters |
| Terminal presentation | ui.rs, ui/* | Measure/layout/draw content and panels, present frames and record mouse hit targets |

```mermaid
flowchart TD
    A[Application] --> O[ops handlers]
    A --> T[TuiViewModel]
    A --> C[RepositoryContext]
    T --> R[RepositoryActivity: read-only busy / closed]
    T --> P[PageViewModel stack]
    T --> M[Panels / prompts / feedback]
    A --> UI[ui::Tui: input decoding and renderer lifecycle]
    UI --> F[FrameState: renderer-owned cache / hit maps]
    U --> UI
    P --> PC[PageContent]
    P --> D[Document + Navigation + Folding + Viewport]
    PC --> V[Status / Refs / Graph / Detail / Blame models]
    C --> S[Repository services]
    C --> Q[ReadScope + QueryExecutor]
    S --> G[Git CLI / libgit2 / filesystem]
    V --> S
    U[Terminal UI] --> T
    U --> P
    U -. implements .-> L[DocumentLayout measurement port]
    P --> L
```

Arrows describe ownership and use, not a strictly linear call stack. Application owns the RepositoryContext, TuiViewModel and pending operations. Modern page models receive only their concrete query services; neither TuiViewModel nor PageViewModel retains a Context. TuiViewModel and RepositoryInfo observe busy/closed state through RepositoryActivity, which exposes no query, write or shutdown methods and does not keep the Context alive. Worker tasks receive cloneable services, paths and cancellation state rather than shared mutable UI state. ui::Tui owns FrameState separately from TuiViewModel. Raw cache, hit-map and panel-measurement fields stay inside UI. ViewModel interaction revisions communicate semantic menu/prefix transitions; the renderer observes them and resets its own panel state. Input decoding borrows the model and renderer state briefly and returns typed commands, without Application callbacks.

## Context, dependency injection and lifetime

[RepositoryContext](../src/repository.rs) is a typed composition root for one opened worktree session. It constructs concrete Status, Diff, Refs, History, Blame, Summary and Operation services around shared lifecycle state.

| Mechanism | Contract |
|---|---|
| Application::new | Constructs and owns a Context; accepted application shutdown also closes that session |
| Application::with_context | Uses a caller-owned Context; UI shutdown releases its pages/subscriptions without closing the shared session |
| RepositoryContext::try_from(Rc<git2::Repository>) | Fallibly composes a session from an existing repository with the default executor |
| RepositoryContext::clone | Shares services, read cancellation and write admission |
| Query-service clones / RepositoryActivity | Do not extend Context lifetime; the owner must outlive its consumers |
| Context shutdown | Rejects while a write is outstanding; otherwise rejects new work and cooperatively cancels reads without joining workers on the UI thread |
| QueryHandle drop | Cancels that read session |
| OperationHandle drop | Abandons result delivery; does not cancel an accepted write |
| Final Context drop | Closes admission and cancels reads; already issued write permits remain valid |

Application stores the Context privately. `new` creates a standalone session and enables session shutdown; `with_context` retains a shared owner handle but leaves explicit shutdown to the host. All Application fields, including TuiViewModel, are private. Integration-style crate tests use explicit `#[cfg(test)]` inspection helpers; no presentation accessor is compiled into production. Production ops code does not receive Application.

Fallible type conversions use standard TryFrom: RepositoryContext from Rc<git2::Repository>, and Revision from a borrowed git2::Reference. `open(path)` and `with_executor(repository, executor)` remain named entry points because they express I/O or an additional scheduling policy. Reference classification that intentionally filters hidden refs remains an Option-returning query rather than an error-producing conversion.

The Context uses `Rc` for UI-thread ownership. Worker-visible state uses appropriate Arc/channel/atomic ownership. Context is not a cross-thread mutable application store.

Two explicit ports exist: public `QueryExecutor` injection through `RepositoryContext::with_executor`, and crate-private `DocumentLayout` injection into pages. Graph lane projection and syntax preparation also use presentation closures executed on workers. The default executor admits at most 16 active query tasks; saturation returns Busy. It is not an unbounded queue or fixed worker pool, and the task limit is not a total process-thread limit.

This is scoped, typed DI and lifecycle ownership. There is no Any registry, factory dependency manager, canonical worktree registry, or independent ProfileContext. Hosts needing multiple views should share an owner-managed Context. Separately opening the same worktree produces independent in-process gates; external Git clients remain outside those gates. Extracting reusable DI/service crates requires a concrete consumer and an explicit public API policy; it is not a pending refactor.

## Entities and page composition

| Entity | Meaning and boundary |
|---|---|
| TuiViewModel | Private presentation state; exposes read-only queries and named lifecycle/interaction transitions, not mutable aggregate getters |
| FrameState | Renderer-owned frame cache, hit maps and workflow geometry. Raw fields and lifecycle belong to ui::Tui; the model holds no FrameState |
| StatusSnapshot / StatusEntry | Query values containing paths, index/worktree XY status and untracked paths; not UI nodes |
| FileKey / FileScope | Path plus Unstaged/Staged/Untracked query identity; merged Changes is a presentation grouping |
| Reference / CommitSummary / HistoryEntry | Reference classification, commit metadata and parent/reference relationships |
| HistoricalManifest / HistoricalFile | Commit/Stash summary and file comparison endpoints |
| SourceDiff | Canonical diff text, files and hunks, optional preview identity, and optional canonical source for full-context presentation |
| ChangeBlock | A contiguous added/deleted region inside a hunk; a hunk can contain several blocks |
| PreviewSnapshot / WriteGuard | Internal source identity and pre-write revalidation; not an atomic external-worktree lock |
| DiffResult / DiffSnapshot | Public patch result and request; DiffSnapshot is a compatibility alias, not a write-authorizing version token |
| DiffPresentation / SyntaxPreparation | Repository source plus explicit OnDemand/Background syntax preparation policy |
| Item / ItemData | Presentation-tree node and target data: group, directory, file, commit, diff line, error, loading entry, etc. |
| DocumentChange / SubtreePatch | Unchanged, full replacement or subtree replacement protocol |
| QueryHandle / QueryEvent | Single-consumer read results, demand requests, cancellation, batches and successful completion; terminal errors can follow partial batches |
| OperationRequest / OperationHandle | Typed public write intent and exclusively owned completion delivery |

An Item is not necessarily one terminal row: wrapping can produce multiple rows, and side-by-side presentation combines source-side information. Item IDs identify presentation nodes; the document also tracks occurrence keys where IDs repeat. ItemData intentionally mixes display and action-target data and is not a UI-independent domain schema.

```text
PageViewModel
  +-- PageContent: exactly one of
  |     StatusViewModel  -> Changes / Staged / Stashes + embedded GraphViewModel
  |     RefsViewModel    -> Branches / Remotes / Tags
  |     GraphViewModel   -> standalone history graph
  |     DetailViewModel  -> Commit or Stash manifest + demanded file diffs
  |     BlameViewModel   -> batched source lines and shared commit metadata
  |     Static          -> synchronous compatibility projection
  +-- Document          -> Items, keys, parent/sibling/subtree/heading indexes
  +-- Navigation        -> cursor, indexed group switching, cyclic search and invalid-selection gap
  +-- Folding           -> configured policy, scoped/global transitions and private user overrides
  +-- Viewport          -> actual document size, scroll anchor, height cache
  +-- search, pending review and diff presentation options
```

There are no separate StatusPage/RefsPage/GraphPage structs or runtime page providers. PageContent is a closed enum coordinating capabilities. Commit and Stash reuse DetailViewModel. `view_model/document.rs` defines Items, updates and node generation; `view_model/page/document.rs` owns indexed document storage and topology-aware range replacement. Navigation owns cyclic candidate traversal and indexed group selection; Folding owns global/scoped collapse policy transitions; Viewport owns replacement measurement invalidation. Document supplies indexed root ranges for scoped folding. PageViewModel coordinates selection/source identity, anchors and projection across these components.

Application startup and navigation handlers directly select background or synchronous constructors and supply the terminal `DocumentLayout` implementation. No separate page factory or forwarding constructor layer is used. Synchronous CLI/legacy Item projection lives in `view_model/compatibility/` (Status, Commit, Stash, Refs, Graph, Blame and history helpers); modern read state remains in the corresponding ViewModels. There is no second application-owned page implementation tree. Both synchronous and background constructors accept a measurement port; they do not construct terminal layouts. Status additionally receives StatusService, DiffService and HistoryService; Refs receives RefsService, Graph receives HistoryService, and Detail/Blame receive their respective service. RepositoryInfo owns an injected SummaryService and RepositoryActivity. Compatibility constructors accept an explicit repository handle instead of resolving one from a Context. Their separate projection preserves synchronous/legacy ordering and output; merging these paths is conditional on matching behavior rather than a required architectural cleanup.

`ops/` is a sibling of `application/`, `view_model/` and `repository/`, preserving upstream's operation-handler entry point. Its `command` child owns declarative Op/Menu/argument/binding contracts independently of executable handlers. Config and presentation can import that child without invoking operation implementations. UI input/binding interpretation produces typed `InputCommand` values carrying the shared `command::Op`; ops handlers turn that intent and a captured target into an Action. Application owns dispatch order, prompts, pending-write delivery and lifecycle. Sibling placement does not enforce dependency inversion. Action distinguishes typed requests and small, consumed-once continuations. No operation callback receives Application or Term. Page callbacks receive only PageViewModel, repository resolution receives a repository reference, command builders receive flags, and prompt/picker continuations receive the selected value (and, for a picker, flags captured before opening it). Application coordinates workflow interaction and dispatches each returned action. The UI interpreter does not call Application; it returns an operation plus an optional workflow-parent key path. TuiViewModel fields are private: page-stack changes, Prompt/Picker lifecycle, prefix/help/menu transitions, argument edits and command/feedback installation use explicit methods. UI records rendering data through FrameState; it cannot assign model fields. No `TuiViewModel_mut`-style aggregate port exists in production. Test-only helpers can prepare deliberately inconsistent fixtures without weakening the production boundary. Stateful Application coordination is implemented as inherent `impl Application` methods; PageViewModel target selection is an inherent method as well. Free functions remain appropriate for independent value transformations and command construction.

## Read, demand and render flow

```text
Application update tick
  -> PageViewModel::poll_background
  -> PageContent::poll -> concrete model consumes its query results
  -> DocumentChange -> install document/subtrees, restore selection and anchors
  -> inspect visible/expanded nodes and pending review target
  -> PageContent::demand -> model requests required repository data
  -> service query worker -> data and presentation preparation
  -> subsequent tick consumes the next results
  -> Application::draw
       -> UI prepares viewport geometry (resize can change the selection)
       -> view_model/commands/presentation.rs projects metadata for that selection
       -> UI draws using document + CommandPresentation and presents changed frame cells
```

Page-stack transitions explicitly cover and activate pages. Covering cancels their query subscriptions (including inline Graph and demanded Detail/Refs reads), while keeping the materialized document, folds and selection. Covered background pages do not start reads during repository-wide refresh. Synchronous compatibility pages own no subscriptions and retain their normal refresh-after-write behavior. Activation refreshes the retained window; the previous projection remains visible until results arrive. Graph/Refs/Detail/Blame and picker admission returning `Busy` is retried after 50 ms on update ticks rather than blocking input or permanently failing a new page during cancellation. Other query errors remain explicit. This is subscription restart, not a persistent server-side history cursor.

Prompt, Confirm and Picker share the ordinary Application update pump, including idle ticks at up to 16 ms intervals; they do not pause result consumption. Deferred file actions wait until Prompt/Picker releases interaction ownership. A picker covers the underlying page's reads until it closes, freeing demand-worker capacity for candidates. Modern interactive revision pickers open before loading candidates through RefsService; batches preserve the search and selected value, show loading/limit errors, and retain the existing reference budgets. Candidates follow the service's reference order with the default first; they are not globally sorted by commit time. Explicit synchronous/headless operation keeps its compatibility picker and caches sort keys once.

Status titles are available before query completion. Status separates tracked status, untracked discovery, metadata and demanded file/directory reads. Refs and Graph maintain bounded demand sessions. Detail reads a manifest before loading requested file patches. Syntax preparation lives in `view_model/syntax.rs` with a private parser and accepts `SourceDiff`. It is presentation preparation, shared by page workers and the terminal compatibility adapter; Repository does not depend on it. It is normally performed off-thread; missing background spans render as plain diff rather than parsing during draw. Legacy OnDemand syntax remains supported for synchronous output. Query/preview/history budgets protect interactivity, and refresh does not bypass them. Loaded data and cached measurements are neither a repository-wide content index nor a global memory ceiling.

Status file diff/preview/highlight updates can replace only the corresponding subtree. Unrelated measured heights survive. Same-topology replacements retain indexes; structural changes still splice a flat vector and reindex once per batch. Complete snapshots and other page models can still rebuild the full projection. This is not a fully incremental persistent tree.

`CommandPresentation` is one-frame data: labels, target classification, separate document/workflow availability, contextual hints and workflow target lines. The workflow availability uses the captured workflow target; document availability uses the current selection. UI does not create handlers, resolve branch endpoints or query Git during drawing. Command entries cover the visible binding surface, so hidden network workflows are not evaluated on every normal frame. Application input still checks current command availability and freshness when dispatching; display data does not authorize a write.

Command labels receive `ops::CommandContext`, a read-only value containing selected/captured target data, display options and group names. It implements `From<&TuiViewModel>` in the presentation layer; ops never receives the whole model. Domain-specific typed ItemData and narrow page actions remain internal shared contracts. This is not a claim that ops is a completely standalone domain crate. Contextual hint and label projection live under `view_model/commands/`, not Application. Repository-dependent legacy labels still read metadata synchronously through the explicit projector and remain a performance item below.

The frame is prepared before command projection. Changing geometry may clamp the selection; projecting earlier would produce hints for the previous row. All ordinary, command-feedback and stash-feedback draws use the same Application entry point. Missing projected command metadata is an internal composition error rather than a fallback into handler execution from UI.

## Input and mutation flow

```text
Key/mouse event
  -> interaction-owner priority and effective bindings
  -> Op + current/captured ItemData target
  -> availability, freshness and selection checks
  -> Action + explicit ActionContext -> arguments/confirmation
  -> OperationPlan (commands + captured source guard) or public OperationRequest
  -> OperationService write admission -> background validation and execution
  -> OperationHandle result -> Application feedback and page refresh
```

`Op` is a user-facing command intent. `Action` is an owned enum dispatched by `application/actions.rs`:

- Edit/Paths/StageChanges/Patch carry captured data and immutable source ranges; their producers receive no Application.
- Page callbacks accept only `&mut PageViewModel`; navigation, folding, display options and search-repeat can run without Application or Term.
- Clipboard, page navigation, mode entry, feedback-bearing review jumps and refresh requests are data interpreted by Application adapters.
- Search carries direction; ShowHistory carries scope and graph intent; PromptHistory captures its initial revision. Application owns their prompt and navigation coordination. History-page creation propagates errors before replacing existing pages.
- Transfer captures the selected local/remote/current target and direction before prompts. Application composes workflow flags and remote selection, while Repository resolves branch/refspec policy. Legacy upstream/push-remote operations use repository resolution and pure command builders. Their configuration/upstream setup and transfer commands share one ordered OperationService batch, stop on failure, and retain the source branch captured before prompting.
- CommandRequest selects either one interactive command or a background batch. Its builder receives only the matching menu's flags; no command executes during availability checks. Environment overrides, stdin and command ordering survive dispatch.
- Prompt/Confirm/PickRevision request user interaction; continuations return another Action rather than manipulating Application. Cancellation drops the continuation without executing it. Picker defaults and source targets are captured, and picker arguments are frozen before interaction.
- Resolve defers repository-dependent preparation to invocation and returns the next Action. It receives a libgit2 repository reference, not RepositoryContext, write services or presentation state. Current resolvers read metadata and build commands; Rust's `&Repository` alone is not a type-level guarantee against libgit2 writes. Keeping all writes in OperationService remains an implementation constraint.
- Discard and Block carry immutable scopes/ranges. Application owns confirmation policy, block revalidation and feedback; Repository owns path/patch planning and write guards. The old unrestricted Workflow callback and forwarding changes module have been removed.
- Quit/OpenMenu/ToggleArg/ReviewMutation/EditFile are host interaction requests; their transitions live under Application rather than operation handlers.

Actions and callbacks are consumed once; no shared mutable callback or `Rc::get_mut` uniqueness assertion is needed. Reviewed writes retain the same per-invocation ActionContext guard through OperationPlan. Deferred and nested actions use the same dispatcher; Application stores no ambient mutation guard.

`OperationRequest` is the UI-independent public write API and currently covers StagePaths, UnstagePaths, PushBranch, FetchBranch and StashWorktree. Interactive workflow handlers in `ops/` can still build commands/patches through Application execution adapters. Internal captured commands all use OperationPlan for execution; not all workflow command construction has migrated into Repository.

EditRequest and PatchOperation/PatchSelection centralize file/path edits, cleanup and selected-diff operations in `repository/operations/edit.rs`. File/Hunk/Lines selections retain an immutable source; patch serialization happens only when invoked, not when command hints inspect availability. Application dispatches captured edit requests; destructive confirmation and feedback remain application responsibilities. Mixed Changes discard and all clean-scope preflight belong to Repository. This is not yet a complete domain operation API for every workflow.

When a selected item disappears after a write/refresh, the page keeps an invalid-selection gap instead of silently authorizing the neighboring item. An explicit click reselects the displayed target, including when it occupies the same fallback row; write freshness checks still apply. Directory/group actions use captured path scopes and freshness checks. Reviewed diff actions additionally use source snapshots/canonical patches where applicable. These checks must not be confused with atomic locking against an external editor or Git process. Dependent command batches share one admission and stop on failure. Before the first commit, Unstage removes only the selected index entries and keeps worktree content; staged discard removes selected added content. Both interactive and public path requests use the same repository planning rules. Cleanup rejects empty/NUL scopes and oversized argv before any write. Stash recovery uses an identified temporary object and explicit partial outcomes. Writes have no automatic read-style timeout or cancellation.

Pull workflows capture branch identity and HEAD OID before prompting and carry that checkout guard into the complete operation plan. The worker revalidates it before running any upstream/pushRemote setup or pull command. A changed checkout or HEAD rejects the batch. This check does not lock out external Git processes after validation.

Editor configuration rejects empty or unbalanced commands. POSIX parsing uses shlex to construct argv without shell execution; the existing Windows `cmd /C` path uses Windows double-quote/backslash argv rules. Paths containing spaces are preserved. The shlex dependency was already present transitively and is now explicit for this parser.

Input priority is derived as Help, Picker, Prompt, Workflow, Prefix, then Document. InteractionOwner shares that decision across relevant input/presentation paths; it does not replace all mode fields with one stored algebraic state machine.

## Current architectural limits

Only unresolved implementation/performance work is listed here. Supported compatibility behavior, protective budgets and optional reuse directions are documented in their owning sections above.

| Remaining work | Current impact | Next step |
|---|---|---|
| Synchronous workflow metadata | Some visible command labels/endpoints use libgit2 while Application projects a frame. Slow metadata access can delay input/rendering; hidden workflows are already excluded. | Move these reads behind cached/asynchronous repository metadata. |
| Large structural document updates | A topology-changing batch still splices a flat vector and reindexes it; some page updates rebuild the complete projection. Large loaded documents can spend significant time updating. | Measure representative large-repository updates, then optimize the demonstrated rebuild/indexing cost. |

## Root module placement

Root placement follows ownership and dependency direction rather than file size. A `name.rs` plus `name/` is one Rust module namespace, not two architecture layers.

| Module | Placement and rationale |
|---|---|
| main.rs / lib.rs | Binary/library entry and composition surface. |
| application | Owns assembly, session lifecycle, interaction coordination and dispatch. |
| ops | Owns handlers and captured actions. `ops/command.rs` and `ops/command/` contain shared intents, Menu identifiers, arguments, bindings and key parsing; these children do not depend on Application or ViewModel. Serialized names remain unchanged. |
| repository | Owns repository sessions, query/operation services, source data and Git/filesystem adapters; no presentation dependency. |
| view_model | Owns presentation state and Item projection. `view_model/syntax.rs` and its private parser prepare syntax/diff spans for workers and compatibility rendering; they are not a repository capability. |
| ui | Owns terminal layout, drawing, input surfaces and hit targets. |
| config | Owns configuration schema/provider, `config/default_config.toml` and shared style values in `config/style.rs`. `igit::style` remains a public re-export of the same module for existing callers. Style values do not depend on configuration loading or UI state. |
| utils | Owns only pure shared helpers: `utils/identity.rs` provides process-local fingerprints; `utils/display.rs` escapes text/paths safely. No repository, ViewModel or Application dependencies. Domain-specific helpers remain in their owning modules. |
| cli | Public startup/completion contract, independent of page runtime state. |
| error | Public integration/legacy error boundary. Repository query/operation protocols also define their own errors. |
| tests | The cfg(test) integration harness; not a production architecture layer. |

Namespace ownership does not grant permission to import sibling implementation details. In particular, Config imports the declarative `ops::command` child, not handlers, and Repository imports pure utils, not ViewModel syntax. There are no root forwarding files for moved private modules; the public `style` re-export is the explicit compatibility exception.

## Blame presentation and configuration policy

Modern Blame uses one item per source line. Attribution metadata is shared through the repository's interned BlameCommit records, rather than inserting a commit-summary header before each run. A separate renderer draws a fixed attribution gutter (short hash, author, date on wide terminals), separator, stable five-column source line number and highlighted code. At narrower widths it drops the date, then hash, while preserving author and code; extremely narrow terminals prioritize source coordinates and code. The source column does not shift as batches arrive. Code is not dimmed by default.

The two-row Blame identity/selected-commit header stays pinned while scrolling and displays the selected author's full available name, date and summary. Uncommitted attribution is presented as Worktree / You, not an all-zero commit. Enter and `v b` keep their commit/parent navigation using original source coordinates. The same document layout measures and paints both body and pinned rows. The explicit legacy UI preset still has its own presentation, not configuration migration behavior.

Regression coverage checks author and Worktree visibility at 144/80/48 columns, CJK column alignment, pinned-header scrolling, Enter-to-commit and parent tracing. A [rendered test-frame preview](../../docs/igit-blame-preview.png) illustrates the layout.

This is an unreleased project: config discovery uses only the `igit` directory. No ugit/gitu directory fallback, old editor-variable aliases, automatic keybinding rewriting or old next_hunk/previous_hunk serde aliases are retained. Current custom bindings are validated normally. File-editor precedence is IGIT_SHOW_EDITOR, VISUAL, EDITOR, GIT_EDITOR.

## Portable default bindings

The modern default map uses ordinary keys/sequences rather than Ctrl/Alt/Command combinations. Custom bindings and the explicit legacy preset can still use modifiers. Standard optional text-editing aliases remain supported; no editing action depends on them.

| Action | Default entry |
|---|---|
| Blame / trace parent from Blame | `v b` (also available on collapsed tracked Status files) |
| Side-by-side | `v p` or existing `v d s`; the former `v b` alias now opens Blame |
| Unified | `v u` or `v d u` |
| Old / new diff side | `v Left` / `v Right` (also `v d Left` / `v d Right`) |
| Previous / next file | `v [` / `v ]` |
| Stage / discard enclosing block | `? z s` / `? z d`; Space/Discard on a selected block still work |
| Navigation options | `v m`: k/j visual lines, p/n siblings, a parent, u/d half-page, y/e scroll |
| Pull workflow | `? i` |
| Previous search result | Shift+N while search owns input, or `? n` |
| Picker | arrows or Tab/Shift+Tab; Enter accepts, Esc cancels |

## Maintaining this overview

Update this guide and the source-level overview in the same change when visible UI areas, terminology, composition, constructors, lifetime rules or mutation contracts change. Keep the diagrams tied to actual entities. Describe existing coupling explicitly; proposed architecture belongs in a separate proposal.

Review entry points: [Application](../src/application.rs), [operation handlers](../src/ops.rs), [TuiViewModel](../src/view_model.rs), [RepositoryContext](../src/repository.rs), [PageViewModel](../src/view_model/page.rs), [PageContent](../src/view_model/page/content.rs), [query protocol](../src/repository/query.rs), [operation protocol](../src/repository/operations.rs), and [terminal composition](../src/ui.rs).

Dated review/evidence documents remain historical records. This file is the current map; benchmark numbers, exhaustive shortcut tables and old implementation inventories should not be copied into it.
