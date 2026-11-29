// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Shared state, long-running tasks and the quiet background work.

use serde::Serialize;
use atlas_core::ai::runtime::Server;
use atlas_core::cleanup::Finding;
use atlas_core::plan::Plan;
use atlas_core::settings::{AppPaths, Settings};
use atlas_core::tree::Tree;
use atlas_core::util::{path_key, Cancel};
use atlas_core::{db, organize, ops, scan};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

pub struct Loaded {
    pub tree: Tree,
    /// Files changed in a way that needs a new scan to show.
    pub stale: bool,
}

pub struct Inner {
    pub paths: AppPaths,
    pub settings: Mutex<Settings>,
    pub trees: Mutex<HashMap<String, Arc<RwLock<Loaded>>>>,
    pub tasks: Mutex<HashMap<u64, Cancel>>,
    pub plans: Mutex<HashMap<u64, Plan>>,
    pub findings: Mutex<Vec<Finding>>,
    pub model: Mutex<Option<Server>>,
    pub recovery: ops::Recovery,
    next_plan: AtomicU64,
}

#[derive(Clone)]
pub struct App(pub Arc<Inner>);

/// A poisoned lock only means a task panicked; the data is still usable.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    pub fn open() -> anyhow::Result<App> {
        let paths = AppPaths::discover()?;
        let settings = paths.load_settings();
        let mut conn = db::open(&paths.database())?;
        // If the command line is changing files right now, there is nothing
        // to recover and touching the journal would be wrong.
        let recovery = match paths.lock_changes() {
            Ok(_lock) => ops::recover(&mut conn)?,
            Err(_) => ops::Recovery::default(),
        };
        Ok(App(Arc::new(Inner {
            settings: Mutex::new(settings),
            trees: Default::default(),
            tasks: Default::default(),
            plans: Default::default(),
            findings: Default::default(),
            model: Default::default(),
            recovery,
            paths,
            next_plan: AtomicU64::new(1),
        })))
    }
}

impl Inner {
    pub fn conn(&self) -> anyhow::Result<atlas_core::rusqlite::Connection> {
        db::open(&self.paths.database())
    }

    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    pub fn guard(&self) -> atlas_core::protect::Guard {
        self.paths.guard(&self.settings())
    }

    pub fn scan_options(&self) -> scan::Options {
        let s = self.settings();
        scan::Options {
            performance: s.performance,
            exclude: s.excluded_folders,
        }
    }

    pub fn keep_plan(&self, plan: Plan) -> u64 {
        let id = self.next_plan.fetch_add(1, Ordering::SeqCst);
        let mut plans = lock(&self.plans);
        // Only the most recent previews are kept.
        plans.retain(|&k, _| k + 4 > id);
        plans.insert(id, plan);
        id
    }

    /// The index for a scanned location, loaded from disk the first time.
    pub fn tree(&self, root: &str) -> anyhow::Result<Arc<RwLock<Loaded>>> {
        let key = path_key(root);
        if let Some(t) = lock(&self.trees).get(&key) {
            return Ok(t.clone());
        }
        let file = self.paths.snapshot_for(root);
        let tree = Tree::load(&file)
            .map_err(|_| anyhow::anyhow!("{root} has not been scanned yet"))?;
        let loaded = Arc::new(RwLock::new(Loaded { tree, stale: false }));
        lock(&self.trees).insert(key, loaded.clone());
        Ok(loaded)
    }

    /// Bring loaded indexes up to date after files moved.
    pub fn files_changed(&self, folders: &[std::path::PathBuf]) {
        // Keep only the outermost folders.
        let mut tops: Vec<&std::path::PathBuf> = Vec::new();
        for f in folders {
            if !folders
                .iter()
                .any(|o| o != f && f.starts_with(o))
            {
                tops.push(f);
            }
        }
        let trees: Vec<_> = lock(&self.trees).values().cloned().collect();
        let opts = self.scan_options();
        for shared in trees {
            let mut loaded = shared.write().unwrap_or_else(|e| e.into_inner());
            let root = loaded.tree.meta.root.clone();
            let mine: Vec<_> = tops
                .iter()
                .filter(|f| atlas_core::util::is_within(&f.to_string_lossy(), &root))
                .collect();
            if mine.is_empty() {
                continue;
            }
            let at_root = mine
                .iter()
                .any(|f| path_key(&f.to_string_lossy()) == path_key(&root));
            if at_root || mine.len() > 12 {
                loaded.stale = true;
                continue;
            }
            for f in mine {
                if scan::refresh(&mut loaded.tree, f, &opts, &Cancel::new()).is_err() {
                    loaded.stale = true;
                }
            }
            let _ = loaded.tree.save(&self.paths.snapshot_for(&root));
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub task_id: u64,
    pub detail: String,
    pub note: String,
    pub fraction: Option<f64>,
}

/// Reports progress for one task, at most ten times a second.
pub struct Reporter {
    app: AppHandle,
    id: u64,
    last: Instant,
}

impl Reporter {
    pub fn send(&mut self, note: impl Into<String>, detail: impl Into<String>, fraction: Option<f64>) {
        let done = fraction.is_some_and(|f| f >= 1.0);
        if !done && self.last.elapsed() < Duration::from_millis(100) {
            return;
        }
        self.last = Instant::now();
        let _ = self.app.emit(
            "progress",
            Progress {
                task_id: self.id,
                note: note.into(),
                detail: detail.into(),
                fraction,
            },
        );
    }
}

pub fn share(done: u64, total: u64) -> Option<f64> {
    (total > 0).then(|| done as f64 / total as f64)
}

/// Run blocking work off the interface thread.
pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    match tauri::async_runtime::spawn_blocking(f).await {
        Ok(r) => r.map_err(|e| ops::plain_error(&e)),
        Err(e) => Err(format!("The task stopped unexpectedly: {e}")),
    }
}

/// Blocking work that can report progress and be cancelled.
pub async fn task<T: Send + 'static>(
    app: AppHandle,
    state: App,
    task_id: u64,
    f: impl FnOnce(&Inner, &Cancel, &mut Reporter) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    let cancel = Cancel::new();
    lock(&state.0.tasks).insert(task_id, cancel.clone());
    let inner = state.0.clone();
    let result = blocking(move || {
        let mut reporter = Reporter {
            app,
            id: task_id,
            last: Instant::now() - Duration::from_secs(1),
        };
        f(&inner, &cancel, &mut reporter)
    })
    .await;
    lock(&state.0.tasks).remove(&task_id);
    result
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Watched {
    folder: String,
    moved: u64,
    waiting: u64,
    error: String,
}

/// Every half minute: unload an idle model, and every few minutes look at the
/// folders the user asked to keep tidy. Nothing else runs in the background.
pub fn background(app: AppHandle, state: App) {
    std::thread::spawn(move || {
        let mut tick = 0u64;
        let mut told: HashMap<String, u64> = HashMap::new();
        let _ = atlas_core::thumbs::trim(
            &state.0.paths.thumbs(),
            state.0.settings().thumbnail_cache_mb << 20,
        );
        loop {
            std::thread::sleep(Duration::from_secs(30));
            tick += 1;
            let inner = &state.0;
            let settings = inner.settings();
            if let Ok(mut model) = inner.model.try_lock() {
                let idle = settings.ai.idle_unload_seconds.max(30);
                if model
                    .as_ref()
                    .is_some_and(|m| !settings.ai.enabled || m.last_used.elapsed().as_secs() >= idle)
                {
                    *model = None;
                }
            }
            if !tick.is_multiple_of(6) {
                continue;
            }
            for w in &settings.watched {
                let result = (|| -> anyhow::Result<(u64, u64)> {
                    let template = organize::presets()
                        .into_iter()
                        .chain(settings.templates.clone())
                        .find(|t| t.id == w.template)
                        .ok_or_else(|| anyhow::anyhow!("Its template no longer exists"))?;
                    let request = organize::Request {
                        sources: vec![w.folder.clone()],
                        destination: w.destination.clone(),
                        template,
                        include_subfolders: false,
                        keep_organised: true,
                        exclude: vec![],
                    };
                    let guard = inner.guard();
                    let opts = scan::Options {
                        performance: scan::Performance::Battery,
                        exclude: vec![],
                    };
                    let plan =
                        organize::build_plan(&request, &guard, &opts, &Cancel::new(), |_| {})?;
                    let ready = plan.items.iter().filter(|i| i.selected).count() as u64;
                    let unsure = plan
                        .items
                        .iter()
                        .filter(|i| i.bucket == atlas_core::plan::Bucket::Review)
                        .count() as u64;
                    if !w.automatic || ready == 0 {
                        return Ok((0, ready + unsure));
                    }
                    let Ok(_changing) = inner.paths.lock_changes() else {
                        return Ok((0, ready + unsure));
                    };
                    let mut conn = inner.conn()?;
                    let out = ops::execute(
                        &mut conn,
                        &guard,
                        &plan,
                        // Automatic rules never delete originals across drives.
                        ops::ExecOptions::default(),
                        &Cancel::new(),
                        |_| {},
                    )?;
                    inner.files_changed(&out.touched);
                    Ok((out.moved + out.copied, unsure + out.failed))
                })();
                let (moved, waiting, error) = match result {
                    Ok((m, w)) => (m, w, String::new()),
                    Err(e) => (0, 0, ops::plain_error(&e)),
                };
                // Only speak up when something changed.
                let key = path_key(&w.folder);
                let seen = told.insert(key, waiting);
                if moved > 0 || (waiting > 0 && seen != Some(waiting)) || (!error.is_empty() && seen.is_none()) {
                    let _ = app.emit(
                        "watch",
                        Watched {
                            folder: w.folder.clone(),
                            moved,
                            waiting,
                            error,
                        },
                    );
                }
            }
        }
    });
}
