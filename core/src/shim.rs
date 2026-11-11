//! Tauri의 AppHandle이 하던 일(이벤트 전달, 상태 보관, 비동기 실행, 에셋 읽기)을 UI 프레임워크와 무관하게 대신한다.
//! 기존 백엔드 코드를 거의 그대로 쓰기 위해 같은 메서드 이름을 유지한다.
use serde::Serialize;
use std::{any::{Any, TypeId}, collections::HashMap, path::PathBuf, sync::{Arc, Mutex, OnceLock}};

/// 백엔드가 UI로 보내는 이벤트. 이름과 JSON 내용은 예전 Tauri 이벤트와 같다.
#[derive(Clone, Debug)]
pub struct CoreEvent {
    pub name: String,
    pub payload: serde_json::Value,
}

struct Shared {
    sender: tokio::sync::mpsc::UnboundedSender<CoreEvent>,
    states: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    resources: Mutex<PathBuf>,
    main_thread: Mutex<Option<MainThreadDispatcher>>,
}

type MainThreadDispatcher = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

#[derive(Clone)]
pub struct AppHandle {
    shared: Arc<Shared>,
}

/// 백엔드를 초기화하고 UI가 받을 이벤트 수신기를 돌려준다. 한 번만 부른다.
pub fn init(resources: PathBuf) -> (AppHandle, tokio::sync::mpsc::UnboundedReceiver<CoreEvent>) {
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    let shared = Arc::new(Shared { sender, states: Mutex::new(HashMap::new()), resources: Mutex::new(resources), main_thread: Mutex::new(None) });
    let _ = SHARED.set(shared.clone());
    (AppHandle { shared }, receiver)
}

/// `init`으로 만든 핸들. 아직 초기화하지 않았으면 None.
pub fn current() -> Option<AppHandle> {
    SHARED.get().map(|shared| AppHandle { shared: shared.clone() })
}

/// UI가 메인 스레드에서 작업을 실행해 주는 함수를 등록한다. macOS 권한 요청처럼 메인 스레드가 필요한 곳에서 쓴다. `init` 뒤에 부른다.
pub fn set_main_thread_dispatcher(f: impl Fn(Box<dyn FnOnce() + Send>) + Send + Sync + 'static) {
    if let Some(shared) = SHARED.get() { if let Ok(mut slot) = shared.main_thread.lock() { *slot = Some(Arc::new(f)); } }
}

pub trait Emitter {
    fn emit<S: Serialize>(&self, name: &str, payload: S) -> Result<(), String>;
}

impl Emitter for AppHandle {
    fn emit<S: Serialize>(&self, name: &str, payload: S) -> Result<(), String> {
        let payload = serde_json::to_value(payload).map_err(|e| e.to_string())?;
        self.shared.sender.send(CoreEvent { name: name.to_owned(), payload }).map_err(|e| e.to_string())
    }
}

pub struct Asset { pub bytes: Vec<u8> }
pub struct AssetResolver { root: PathBuf }

impl AssetResolver {
    /// `snd:<resources/sounds 기준 경로>` 형식 주소에 해당하는 파일을 읽는다.
    pub fn get(&self, key: String) -> Option<Asset> {
        let rel = key.strip_prefix("snd:")?;
        if rel.split(['/', '\\']).any(|part| part == "..") { return None; }
        std::fs::read(self.root.join("sounds").join(rel)).ok().map(|bytes| Asset { bytes })
    }
}

impl AppHandle {
    pub fn manage<T: Any + Send + Sync>(&self, value: T) {
        if let Ok(mut states) = self.shared.states.lock() { states.insert(TypeId::of::<T>(), Arc::new(value)); }
    }
    pub fn state<T: Any + Send + Sync>(&self) -> Arc<T> {
        let any = self.shared.states.lock().ok().and_then(|states| states.get(&TypeId::of::<T>()).cloned()).expect("state not managed");
        any.downcast::<T>().expect("state type mismatch")
    }
    pub fn asset_resolver(&self) -> AssetResolver {
        AssetResolver { root: self.shared.resources.lock().map(|p| p.clone()).unwrap_or_default() }
    }
    pub fn resources_dir(&self) -> PathBuf { self.shared.resources.lock().map(|p| p.clone()).unwrap_or_default() }
    /// 메인 스레드에서 실행하도록 UI에 맡긴다. 등록된 dispatcher가 없으면 Err.
    pub fn run_on_main_thread(&self, f: impl FnOnce() + Send + 'static) -> Result<(), String> {
        let dispatcher = self.shared.main_thread.lock().ok().and_then(|slot| slot.clone()).ok_or_else(|| "no_main_thread_dispatcher".to_owned())?;
        dispatcher(Box::new(f));
        Ok(())
    }
    /// 앱 종료 요청. UI가 처리하도록 이벤트로 알린다.
    pub fn exit(&self, _code: i32) { let _ = self.emit("exit", serde_json::Value::Null); }
}

pub mod async_runtime {
    use std::{future::Future, sync::OnceLock};
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    pub fn runtime() -> &'static tokio::runtime::Runtime {
        RUNTIME.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().thread_name("cloudroom-async").build().expect("tokio runtime"))
    }
    pub fn spawn<F: Future + Send + 'static>(future: F) -> tokio::task::JoinHandle<F::Output> where F::Output: Send + 'static { runtime().spawn(future) }
    pub fn spawn_blocking<F: FnOnce() -> R + Send + 'static, R: Send + 'static>(f: F) -> tokio::task::JoinHandle<R> { runtime().spawn_blocking(f) }
}
