//! Linux 쪽 플랫폼 셸: StatusNotifierItem 트레이.
use super::{Cmd, TRAY_ICON_PNG};
use futures::channel::mpsc::UnboundedSender;
use ksni::{blocking::{Handle, TrayMethods}, menu::StandardItem, Icon, MenuItem, OfflineReason};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

/// 트레이 아이콘. 놓으면 사라진다.
pub struct Tray {
    handle: Handle<Item>,
    online: Arc<AtomicBool>,
}

struct Item {
    tx: UnboundedSender<Cmd>,
    icon: Icon,
    online: Arc<AtomicBool>,
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        super::APP_ID.into()
    }
    fn title(&self) -> String {
        "Cloudroom".into()
    }
    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![self.icon.clone()]
    }
    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.tx.unbounded_send(Cmd::Show);
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![StandardItem { label: "Cloudroom 종료".into(), activate: Box::new(|item: &mut Self| { let _ = item.tx.unbounded_send(Cmd::Quit); }), ..Default::default() }.into()]
    }
    fn watcher_online(&self) {
        self.online.store(true, Ordering::Relaxed);
    }
    fn watcher_offline(&self, _: OfflineReason) -> bool {
        self.online.store(false, Ordering::Relaxed);
        let _ = self.tx.unbounded_send(Cmd::TrayLost);
        true
    }
}

impl Tray {
    /// 트레이를 보여 줄 곳(패널)이 아직 없어도 만들어 두고 기다린다.
    pub fn new(tx: UnboundedSender<Cmd>) -> Result<Self, String> {
        let mut image = image::load_from_memory(TRAY_ICON_PNG).map_err(|e| e.to_string())?.thumbnail(64, 64).into_rgba8();
        // RGBA를 ARGB로 바꾼다.
        image.pixels_mut().for_each(|pixel| pixel.0.rotate_right(1));
        let icon = Icon { width: image.width() as i32, height: image.height() as i32, data: image.into_raw() };
        let online = Arc::new(AtomicBool::new(true));
        let handle = Item { tx, icon, online: online.clone() }.assume_sni_available(true).spawn().map_err(|e| e.to_string())?;
        Ok(Self { handle, online })
    }

    /// 아이콘을 보여 주는 곳이 지금 있는지. 기본 GNOME에는 없다.
    pub fn is_online(&self) -> bool {
        self.online.load(Ordering::Relaxed)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.handle.shutdown();
    }
}
