use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json};
use axum::routing::get;
use axum::Router;
use serde_json::json;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tower_http::services::ServeDir;
use tracing::error;

pub type BoxFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

#[derive(Clone)]
pub struct WorkerState {
    pub status: String,
    pub restarts: u64,
}

pub struct TaskSupervisor {
    base_delay: Duration,
    max_delay: Duration,
    states: Arc<Mutex<HashMap<String, WorkerState>>>,
    handles: Mutex<Vec<JoinHandle<()>>>,
    stopping: Arc<std::sync::atomic::AtomicBool>,
}

impl TaskSupervisor {
    pub fn new(base_delay_secs: f64, max_delay_secs: f64) -> Self {
        Self {
            base_delay: Duration::from_secs_f64(base_delay_secs.max(0.1)),
            max_delay: Duration::from_secs_f64(max_delay_secs.max(base_delay_secs)),
            states: Arc::new(Mutex::new(HashMap::new())),
            handles: Mutex::new(Vec::new()),
            stopping: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    pub async fn start<F>(&self, name: impl Into<String>, factory: F)
    where
        F: Fn() -> BoxFuture + Send + Sync + 'static,
    {
        let name = name.into();
        {
            let mut states = self.states.lock().await;
            states.insert(
                name.clone(),
                WorkerState {
                    status: "starting".to_string(),
                    restarts: 0,
                },
            );
        }

        let states = Arc::clone(&self.states);
        let stopping = Arc::clone(&self.stopping);
        let base_delay = self.base_delay;
        let max_delay = self.max_delay;
        let wname = name.clone();

        let handle = tokio::spawn(async move {
            let mut delay = base_delay;
            while !stopping.load(std::sync::atomic::Ordering::Relaxed) {
                let started = Instant::now();
                {
                    let mut st = states.lock().await;
                    if let Some(w) = st.get_mut(&wname) {
                        w.status = "running".to_string();
                    }
                }
                factory().await;
                if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                error!("Background worker {} exited unexpectedly", wname);
                if started.elapsed() >= Duration::from_secs(60) {
                    delay = base_delay;
                }
                {
                    let mut st = states.lock().await;
                    if let Some(w) = st.get_mut(&wname) {
                        w.status = "restarting".to_string();
                        w.restarts += 1;
                    }
                }
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(max_delay);
            }
            let mut st = states.lock().await;
            if let Some(w) = st.get_mut(&wname) {
                w.status = "stopped".to_string();
            }
        });

        self.handles.lock().await.push(handle);
    }

    pub async fn snapshot(&self) -> HashMap<String, WorkerState> {
        self.states.lock().await.clone()
    }

    pub async fn stop(&self) {
        self.stopping
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let mut handles = self.handles.lock().await;
        for h in handles.drain(..) {
            h.abort();
        }
    }

    pub fn is_stopping(&self) -> bool {
        self.stopping.load(std::sync::atomic::Ordering::Relaxed)
    }
}

pub struct RuntimeStatus {
    supervisor: Arc<TaskSupervisor>,
    started: Instant,
    ready: std::sync::atomic::AtomicBool,
}

impl RuntimeStatus {
    pub fn new(supervisor: Arc<TaskSupervisor>) -> Self {
        Self {
            supervisor,
            started: Instant::now(),
            ready: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub fn set_ready(&self, ready: bool) {
        self.ready.store(ready, std::sync::atomic::Ordering::Relaxed);
    }

    pub async fn payload(&self) -> serde_json::Value {
        let workers = self.supervisor.snapshot().await;
        let ready = self.ready.load(std::sync::atomic::Ordering::Relaxed);
        let healthy = ready
            && !self.supervisor.is_stopping()
            && workers.values().all(|w| w.status == "running");

        let mut workers_json = serde_json::Map::new();
        for (k, v) in workers {
            workers_json.insert(
                k,
                json!({ "status": v.status, "restarts": v.restarts }),
            );
        }

        json!({
            "status": if healthy { "ok" } else { "not_ready" },
            "uptime_seconds": self.started.elapsed().as_secs(),
            "workers": workers_json,
        })
    }
}

async fn liveness() -> impl IntoResponse {
    Json(json!({ "status": "alive" }))
}

async fn readiness(State(status): State<Arc<RuntimeStatus>>) -> impl IntoResponse {
    let payload = status.payload().await;
    let code = if payload["status"] == "ok" {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (code, Json(payload))
}

pub fn create_health_router(status: Arc<RuntimeStatus>, assets_root: &str) -> Router {
    let cards_dir = format!("{assets_root}/cards/guinea_pigs");
    let _ = std::fs::create_dir_all(&cards_dir);

    Router::new()
        .route("/", get(liveness))
        .route("/health", get(readiness))
        .route("/ready", get(readiness))
        .nest_service("/cards", ServeDir::new(cards_dir))
        .with_state(status)
}
