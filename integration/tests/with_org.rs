//! org-clients loaded beside org: what it contributes reaches org's agenda,
//! capture menu and dispatcher, and follows its options.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use lattice_config::ConfigValue;
use lattice_core::Document as CoreDocument;
use lattice_host::editor::Editor;
use lattice_multibuffer::MultibufferRegistryHandle;
use lattice_plugin_host::{PluginHost, TrustTier};
use lattice_plugin_loader::{LoaderServices, PluginLoader};

const CLIENTS_WASM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/wasm32-wasip2/release/lattice_org_clients_plugin.wasm"
);
const ORG_WASM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../lattice-org-plugin/target/wasm32-wasip2/release/lattice_org_plugin.wasm"
);

fn component_cache() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("component-cache")
}

/// Both components, or `None` (the test skips) when either is not built.
///
/// The skip says so on stderr, in words CI looks for: a suite that skipped
/// every test is green and has tested nothing.
fn components() -> Option<(Vec<u8>, Vec<u8>)> {
    let read = |path: &str| {
        let bytes = std::fs::read(path).ok();
        if bytes.is_none() {
            eprintln!("skipping: component not built: {path}");
        }
        bytes
    };
    Some((read(ORG_WASM)?, read(CLIENTS_WASM)?))
}

/// Both plugins, each under its real manifest with its grant moved into the
/// test's directory.
fn write_plugins(dir: &Path, org: &[u8], clients: &[u8], grant: &Path) {
    // Org reads the test's directory; org-clients writes into it. The real
    // grants follow options that default into the home directory of whoever
    // runs the suite.
    install(dir, org, &format!("fs:read:{}", grant.display()));
    install(dir, clients, &format!("fs:write:{}", grant.display()));
}

/// The seams this harness's loader wires. Org also ships ones (`theme`,
/// `signs`, `llm-tools`, …) that need an editor environment it does not build,
/// and that no test here exercises.
const WIRED_SEAMS: &[&str] = &[
    "scanned-excerpt-source",
    "multibuffer-view-source",
    "modes",
    "grammar",
    "language",
    "help",
    "config",
    "media",
    "picker-source",
    "transient-source",
    "events",
];

/// Install a plugin under its real manifest with `capability` as its only
/// grant and only the seams in [`WIRED_SEAMS`]: the embedded manifest is moved
/// into a `plugin.toml`, so its requirements, modes and exports are what
/// ships.
fn install(dir: &Path, component: &[u8], capability: &str) {
    let real = lattice_plugin_host::manifest::PluginManifest::from_component_bytes(component)
        .expect("the embedded manifest parses")
        .expect("the component embeds its manifest");
    let list = |items: Vec<String>| {
        items
            .iter()
            .map(|i| format!("\"{i}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let gates = real
        .mode_gates
        .iter()
        .map(|(mode, option)| format!("\"{mode}\" = \"{option}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let plugin_dir = dir.join(&real.id);
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        format!(
            "id = \"{}\"\nprovides = [{}]\nrequires = [{}]\ndefault_modes = [{}]\n\
             mode_gates = {{ {gates} }}\nexported_commands = [{}]\ncapabilities = [\"{capability}\"]\n",
            real.id,
            list(
                real.provides
                    .iter()
                    .map(|p| p.as_str().to_string())
                    .filter(|p| WIRED_SEAMS.contains(&p.as_str()))
                    .collect()
            ),
            list(real.requires.clone()),
            list(real.default_modes.clone()),
            list(real.exported_commands.clone()),
        ),
    )
    .unwrap();
    std::fs::write(
        plugin_dir.join("component.wasm"),
        lattice_plugin_host::manifest::without_embedded_manifest(component),
    )
    .unwrap();
}

fn loader_over_editor(editor: &Editor, base: &Path) -> PluginLoader {
    let host =
        Arc::new(PluginHost::with_dirs(component_cache(), base.join("data")).expect("host builds"));
    PluginLoader::with_services(
        host,
        LoaderServices {
            runtime: Some(tokio::runtime::Handle::current()),
            bus: Some(editor.event_bus.clone()),
            command_registry: Some(editor.registry.clone()),
            mode_registry: Some(editor.mode_registry.clone()),
            keymap: Some(editor.keymap.clone()),
            help_topics: Some(editor.help_topics.clone()),
            config_registry: Some(editor.config.clone()),
            media_registry: Some(Arc::new(arc_swap::ArcSwap::from_pointee(
                lattice_mode::MediaSourceRegistry::new(),
            ))),
            agenda_registry: editor
                .services
                .get::<lattice_mode::ScannedExcerptSourceRegistryHandle>()
                .map(|h| (*h).clone()),
            picker_registry: Some(editor.picker_registry.clone()),
            transient_registry: editor
                .services
                .get::<lattice_picker::TransientSourceRegistryHandle>()
                .map(|h| (*h).clone()),
            provider_view_registry: editor
                .services
                .get::<lattice_mode::ProviderViewRegistryHandle>()
                .map(|h| (*h).clone()),
            multibuffer_registry: editor
                .services
                .get::<MultibufferRegistryHandle>()
                .map(|h| (*h).clone()),
            ..Default::default()
        },
    )
}

/// An editor with org and org-clients loaded, `org.directory` at `base`.
/// The clients folder stays at its default; a test that scans one sets
/// `org-clients.directory` under `base`.
/// The loader is returned too: dropping it would unload both.
async fn editor_with_both(base: &Path, org: &[u8], clients: &[u8]) -> (Editor, PluginLoader) {
    lattice_plugin_loader::disable_autoload();
    let mut editor = Editor::boot(CoreDocument::from_text("scratch\n"));
    let plugins = base.join("plugins");
    write_plugins(&plugins, org, clients, base);
    let loader = loader_over_editor(&editor, base);
    loader.discover_and_load(&plugins, TrustTier::Bundled).await;
    for id in ["org", "org-clients"] {
        assert!(
            loader.is_loaded(id),
            "`{id}` loads: {:?}",
            loader.failed_loads()
        );
    }
    set(&mut editor, &format!("org.directory={}", base.display()));
    // The default mode is enabled through the bus and reaches buffers already
    // open on the editor's next tick, as the actor's wake would run it.
    let mode = lattice_mode::ModeId::new("org-clients-mode");
    let buffer = editor.active_buffer_id();
    for _ in 0..settle_budget(200) {
        editor.run_tick_pending();
        if editor
            .active_modes
            .get(&buffer)
            .is_some_and(|m| m.is_active(mode))
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    (editor, loader)
}

fn set(editor: &mut Editor, spec: &str) {
    editor.handle_effect(lattice_grammar::Effect::SetOption {
        spec: spec.to_string(),
    });
}

/// The folder org-clients contributed to `org.agenda-files`, if any.
fn contributed_folder(editor: &Editor) -> Option<String> {
    editor
        .config
        .contributions("org.agenda-files")
        .into_iter()
        .find(|c| c.contributor == "org-clients")
        .and_then(|c| match c.value {
            ConfigValue::List(items) => match items.first() {
                Some(ConfigValue::Str(path)) => Some(path.clone()),
                _ => None,
            },
            _ => None,
        })
}

fn settle_budget(base: usize) -> usize {
    let scale: usize = std::env::var("LATTICE_TEST_SETTLE_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v| *v > 0)
        .unwrap_or(10);
    base.saturating_mul(scale)
}

async fn invoke(editor: &mut Editor, command: &str, args: lattice_grammar::Args) {
    let id = editor
        .registry
        .load()
        .id_by_name(command)
        .unwrap_or_else(|| panic!("`{command}` is registered"));
    let mut out = lattice_host::dispatch::DispatchOutcome::default();
    editor.dispatch_invocation(
        lattice_grammar::CommandInvocation::of(id).with_args(args),
        &mut out,
    );
    apply(editor, out).await;
}

/// Press a key in the open menu, as the renderer does.
async fn press_menu_key(editor: &mut Editor, key: &str) {
    let mut out = lattice_host::dispatch::DispatchOutcome::default();
    editor.do_transient_trigger(key.to_string(), &mut out);
    apply(editor, out).await;
}

/// Do the renderer's part of what a dispatch produced (the editor already
/// applied the rest), and wait for a menu whose build is in flight to seat.
async fn apply(editor: &mut Editor, out: lattice_host::dispatch::DispatchOutcome) {
    for effect in out.effects {
        match effect {
            lattice_grammar::Effect::OpenTransient { source, args } => {
                editor.open_named_transient(source, args);
            }
            lattice_grammar::Effect::OpenPicker { source, args, .. } => {
                let _ = editor.open_picker(source, args);
            }
            lattice_grammar::Effect::OpenPrompt {
                prompt,
                initial,
                on_submit_action,
                buffer_name,
                completion,
            } => {
                editor.open_prompt_line(
                    prompt,
                    initial,
                    on_submit_action,
                    buffer_name,
                    completion.map(|c| *c),
                );
            }
            lattice_grammar::Effect::OpenBuffer { path, force } => {
                let _ = editor.do_edit(path, force);
            }
            _ => {}
        }
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while editor.pending_transient_build.is_some() && std::time::Instant::now() < deadline {
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(50),
            editor.async_landed.notified(),
        )
        .await;
        editor.drain_pending_transient_build();
    }
    editor.run_tick_pending();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_three_contributions_are_made_at_load() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (editor, _loader) = editor_with_both(base.path(), &org, &clients).await;
    for option in [
        "org.agenda-files",
        "org.capture-templates",
        "org.agenda-custom-commands",
    ] {
        assert!(
            editor
                .config
                .contributions(option)
                .iter()
                .any(|c| c.contributor == "org-clients"),
            "org-clients contributes to `{option}`"
        );
    }
    assert_eq!(
        contributed_folder(&editor).as_deref(),
        Some("~/org/clients"),
        "the default folder"
    );
}

/// The folder follows `org-clients.directory`: a change remakes every
/// contribution, with no reload.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changing_the_directory_moves_the_contributions() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader) = editor_with_both(base.path(), &org, &clients).await;
    let elsewhere = base.path().join("work");
    set(
        &mut editor,
        &format!("org-clients.directory={}", elsewhere.display()),
    );
    let want = elsewhere.display().to_string();
    let mut seen = None;
    for _ in 0..settle_budget(200) {
        seen = contributed_folder(&editor);
        if seen.as_deref() == Some(want.as_str()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(seen.as_deref(), Some(want.as_str()));
}

/// A client file is in the ordinary agenda beside your own files.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_file_is_in_the_ordinary_agenda() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let notes = base.path().join("notes");
    let folder = base.path().join("clients");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::create_dir_all(folder.join("archive")).unwrap();
    std::fs::write(notes.join("mine.org"), "* TODO Mine\n").unwrap();
    std::fs::write(folder.join("acme.org"), "* TODO For Acme\n").unwrap();
    std::fs::write(folder.join("archive/initech.org"), "* TODO Finished\n").unwrap();
    let (mut editor, _loader) = editor_with_both(base.path(), &org, &clients).await;
    set(
        &mut editor,
        &format!("org.agenda-files={}", notes.display()),
    );
    set(
        &mut editor,
        &format!("org-clients.directory={}", folder.display()),
    );
    let want = folder.display().to_string();
    for _ in 0..settle_budget(200) {
        if contributed_folder(&editor).as_deref() == Some(want.as_str()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(contributed_folder(&editor).as_deref(), Some(want.as_str()));

    invoke(
        &mut editor,
        "org-agenda-command",
        lattice_grammar::Args::String(String::new()),
    )
    .await;
    let mb = editor
        .services
        .get::<MultibufferRegistryHandle>()
        .map(|h| (*h).clone())
        .unwrap();
    let view = editor
        .buffers
        .by_name("*agenda*")
        .expect("the agenda opened");
    let mut rows = usize::MAX;
    for _ in 0..settle_budget(600) {
        if let Some(h) = mb.handle(view) {
            rows = h.excerpts().len();
            if rows == 2 {
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        rows, 2,
        "your task and Acme's; the archived client is not scanned"
    );
}

/// Org's capture menu shows the client group, and it opens the five
/// templates.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_capture_menu_has_a_client_group() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader) = editor_with_both(base.path(), &org, &clients).await;
    invoke(&mut editor, "org-capture-menu", lattice_grammar::Args::None).await;
    let rows = menu_rows(&editor);
    assert!(
        rows.1
            .iter()
            .any(|(k, l)| k == "e" && l.starts_with("Client")),
        "the client group is in your capture menu: {rows:?}"
    );

    press_menu_key(&mut editor, "e").await;
    let (title, rows) = menu_rows(&editor);
    assert!(title.starts_with("Capture · Client"), "{title}");
    let keys: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
    for key in ["t", "w", "m", "d", "n"] {
        assert!(keys.contains(&key), "`{key}` is in the group: {keys:?}");
    }
}

fn menu_rows(editor: &Editor) -> (String, Vec<(String, String)>) {
    let picker = editor.picker.as_ref().unwrap_or_else(|| {
        panic!(
            "a menu is open; editor said: {:?}",
            editor.last_message.as_ref().map(|m| m.text.clone())
        )
    });
    let spec = picker.transient.as_ref().expect("in transient mode");
    let rows = spec.groups[0]
        .items
        .iter()
        .map(|i| (i.key.concat(), i.label.clone()))
        .collect();
    (spec.title.clone(), rows)
}

/// Without org there is nothing to extend, so org-clients does not load,
/// and `:plugins` says what it is waiting for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_org_it_does_not_load_and_says_why() {
    let Some((_, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    lattice_plugin_loader::disable_autoload();
    let editor = Editor::boot(CoreDocument::from_text("scratch\n"));
    let plugins = base.path().join("plugins");
    let dir = plugins.join("org-clients");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("component.wasm"), &clients).unwrap();
    let loader = loader_over_editor(&editor, base.path());
    loader.discover_and_load(&plugins, TrustTier::Bundled).await;
    assert!(!loader.is_loaded("org-clients"));
    let failed = loader.failed_loads();
    assert!(
        failed
            .iter()
            .any(|f| f.name == "org-clients" && f.error.contains("waiting for `org`")),
        "{failed:?}"
    );
    assert!(
        editor.config.contributions("org.agenda-files").is_empty(),
        "nothing was contributed"
    );
}

/// An editor with both loaded and the clients folder at `<base>/clients`.
async fn editor_with_folder(
    base: &Path,
    org: &[u8],
    clients: &[u8],
) -> (Editor, PluginLoader, PathBuf) {
    let (mut editor, loader) = editor_with_both(base, org, clients).await;
    let folder = base.join("clients");
    set(
        &mut editor,
        &format!("org-clients.directory={}", folder.display()),
    );
    (editor, loader, folder)
}

fn text_arg(text: &str) -> lattice_grammar::Args {
    lattice_grammar::Args::List(vec![lattice_grammar::args::ArgValue::String(
        text.to_string(),
    )])
}

/// Wait until `path`'s text satisfies `ok`, returning the last text read.
async fn settled_file(path: &Path, ok: impl Fn(Option<&str>) -> bool) -> Option<String> {
    let mut text = None;
    for _ in 0..settle_budget(300) {
        text = std::fs::read_to_string(path).ok();
        if ok(text.as_deref()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    text
}

fn last_message(editor: &Editor) -> String {
    editor
        .last_message
        .as_ref()
        .map(|m| m.text.clone())
        .unwrap_or_default()
}

/// Onboarding asks for a name and writes the client's file from the
/// skeleton, creating the folder for the first client.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn onboarding_writes_the_skeleton_and_opens_it() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader, folder) = editor_with_folder(base.path(), &org, &clients).await;
    invoke(
        &mut editor,
        "org-clients-onboard",
        lattice_grammar::Args::None,
    )
    .await;
    assert_eq!(
        editor.pending_prompt_submit_action.as_deref(),
        Some("org-clients-onboard-submit"),
        "the name is asked for"
    );
    invoke(
        &mut editor,
        "org-clients-onboard-submit",
        text_arg("Acme Corp"),
    )
    .await;
    let file = folder.join("acme-corp.org");
    let text = settled_file(&file, |t| t.is_some()).await;
    assert_eq!(
        text.as_deref(),
        Some("#+TITLE: Acme Corp\n#+FILETAGS: :client:\n\n* Context\n* Meetings\n* Tasks\n* Decisions\n* Notes\n")
    );
    let mut open = None;
    for _ in 0..settle_budget(200) {
        open = editor.active_document_path().map(|p| (*p).clone());
        if open.as_deref() == Some(file.as_path()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        open.as_deref(),
        Some(file.as_path()),
        "the new client's file is open"
    );
}

/// An existing client is never overwritten, and the refusal names it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn onboarding_an_existing_client_refuses_and_names_it() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader, folder) = editor_with_folder(base.path(), &org, &clients).await;
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("acme.org"), "* Mine\n").unwrap();
    invoke(&mut editor, "org-clients-onboard-submit", text_arg("ACME")).await;
    assert_eq!(
        std::fs::read_to_string(folder.join("acme.org")).unwrap(),
        "* Mine\n"
    );
    assert!(
        last_message(&editor).contains("acme.org"),
        "{}",
        last_message(&editor)
    );
}

/// The find picker lists the clients, not the archived ones.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn find_lists_the_clients() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader, folder) = editor_with_folder(base.path(), &org, &clients).await;
    std::fs::create_dir_all(folder.join("archive")).unwrap();
    std::fs::write(folder.join("globex.org"), "").unwrap();
    std::fs::write(folder.join("acme.org"), "").unwrap();
    std::fs::write(folder.join("archive/initech.org"), "").unwrap();
    invoke(&mut editor, "org-clients-find", lattice_grammar::Args::None).await;
    assert_eq!(
        settled_picker_rows(&mut editor).await,
        vec!["acme", "globex"]
    );
}

/// Archiving asks, then moves the file into `archive/`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archiving_moves_the_file_after_asking() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader, folder) = editor_with_folder(base.path(), &org, &clients).await;
    std::fs::create_dir_all(&folder).unwrap();
    let acme = folder.join("acme.org");
    std::fs::write(&acme, "#+TITLE: Acme\n* Tasks\n** TODO Ship\n").unwrap();
    let path = acme.display().to_string();

    invoke(&mut editor, "org-clients-archive", text_arg(&path)).await;
    let (question, _) = menu_rows(&editor);
    assert!(question.contains("Archive client `acme`"), "{question}");
    assert!(acme.exists(), "nothing moves before the answer");

    invoke(
        &mut editor,
        "org-clients-archive-confirmed",
        text_arg(&path),
    )
    .await;
    let archived = folder.join("archive/acme.org");
    let text = settled_file(&archived, |t| t.is_some()).await;
    assert_eq!(
        text.as_deref(),
        Some("#+TITLE: Acme\n* Tasks\n** TODO Ship\n")
    );
    for _ in 0..settle_budget(300) {
        if !acme.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(
        !acme.exists(),
        "the original is gone once the copy is on disk"
    );
}

/// An archived client of the same name is never overwritten.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archiving_never_overwrites_an_archived_client() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader, folder) = editor_with_folder(base.path(), &org, &clients).await;
    std::fs::create_dir_all(folder.join("archive")).unwrap();
    let acme = folder.join("acme.org");
    std::fs::write(&acme, "* Now\n").unwrap();
    std::fs::write(folder.join("archive/acme.org"), "* Then\n").unwrap();
    invoke(
        &mut editor,
        "org-clients-archive-confirmed",
        text_arg(&acme.display().to_string()),
    )
    .await;
    assert_eq!(std::fs::read_to_string(&acme).unwrap(), "* Now\n");
    assert_eq!(
        std::fs::read_to_string(folder.join("archive/acme.org")).unwrap(),
        "* Then\n"
    );
    assert!(
        last_message(&editor).contains("already exists"),
        "{}",
        last_message(&editor)
    );
}

async fn settled_picker_rows(editor: &mut Editor) -> Vec<String> {
    for _ in 0..settle_budget(200) {
        editor.run_tick_pending();
        let rows: Vec<String> = editor
            .picker
            .as_ref()
            .filter(|p| p.transient.is_none())
            .map(|p| p.candidates.iter().map(|c| c.raw.display.clone()).collect())
            .unwrap_or_default();
        if !rows.is_empty() {
            return rows;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    Vec::new()
}

/// Press a chord as the renderer does, applying what each key produced.
async fn press_chord(editor: &mut Editor, keys: &str) {
    let expanded = editor.keymap.expand_leader(keys);
    let seq = lattice_protocol::parse_chord_sequence(&expanded).expect("parses");
    let mut partial = Vec::new();
    for c in seq {
        let (_action, out) = editor.dispatch_chord_with_outcome(c, &mut partial);
        apply(editor, out).await;
    }
}

/// `<leader>e` opens the one menu, from any buffer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn leader_e_opens_the_clients_menu() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader, _folder) = editor_with_folder(base.path(), &org, &clients).await;
    press_chord(&mut editor, "<leader>e").await;
    let (title, rows) = all_menu_rows(&editor);
    assert_eq!(title, "Clients");
    let keys: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, vec!["f", "a", "c", "o", "A"]);
}

/// In a client's file the menu names that client.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_menu_names_this_buffers_client() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader, folder) = editor_with_folder(base.path(), &org, &clients).await;
    std::fs::create_dir_all(&folder).unwrap();
    let acme = folder.join("acme.org");
    std::fs::write(&acme, "#+TITLE: Acme\n").unwrap();
    let _ = editor.do_edit(Some(acme), false);
    press_chord(&mut editor, "<leader>e").await;
    assert_eq!(all_menu_rows(&editor).0, "Clients · acme (this buffer)");
}

/// The capture row opens org's Client group, so capture behaves the same
/// from here as from org's own menu.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_capture_row_opens_orgs_client_group() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader, _folder) = editor_with_folder(base.path(), &org, &clients).await;
    press_chord(&mut editor, "<leader>e").await;
    press_menu_key(&mut editor, "c").await;
    let (title, rows) = menu_rows(&editor);
    assert!(title.starts_with("Capture · Client"), "{title}");
    assert!(rows.iter().any(|(k, _)| k == "t"), "{rows:?}");
}

/// The dashboard row asks org for one client's agenda; with no guess, org's
/// chooser lists the clients.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_dashboard_row_asks_which_client() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader, folder) = editor_with_folder(base.path(), &org, &clients).await;
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("acme.org"), "* TODO A\n").unwrap();
    std::fs::write(folder.join("globex.org"), "* TODO G\n").unwrap();
    // Org lists the folder under its own grant, which is the test's base.
    press_chord(&mut editor, "<leader>e").await;
    press_menu_key(&mut editor, "a").await;
    assert_eq!(
        settled_picker_rows(&mut editor).await,
        vec!["acme", "globex"]
    );
}

/// `:help org-clients` is this plugin's page.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_help_page_is_registered() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (editor, _loader, _folder) = editor_with_folder(base.path(), &org, &clients).await;
    let topics = editor.help_topics.load();
    let topic = topics.lookup("org-clients").expect("`:help org-clients`");
    assert!(
        topic.body.render().contains("<leader>e"),
        "the page leads with the key"
    );
}

/// Every row of every group of the open menu.
fn all_menu_rows(editor: &Editor) -> (String, Vec<(String, String)>) {
    let picker = editor.picker.as_ref().unwrap_or_else(|| {
        panic!(
            "a menu is open; editor said: {:?}",
            editor.last_message.as_ref().map(|m| m.text.clone())
        )
    });
    let spec = picker.transient.as_ref().expect("in transient mode");
    let rows = spec
        .groups
        .iter()
        .flat_map(|g| g.items.iter())
        .map(|i| (i.key.concat(), i.label.clone()))
        .collect();
    (spec.title.clone(), rows)
}

/// Org's agenda dispatcher gains the Client dashboard as one row.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_agenda_dispatcher_has_a_client_row() {
    let Some((org, clients)) = components() else {
        return;
    };
    let base = tempfile::tempdir().unwrap();
    let (mut editor, _loader, _folder) = editor_with_folder(base.path(), &org, &clients).await;
    invoke(&mut editor, "org-agenda-menu", lattice_grammar::Args::None).await;
    let (_, rows) = all_menu_rows(&editor);
    assert!(
        rows.contains(&("e".to_string(), "Client".to_string())),
        "{rows:?}"
    );
}
