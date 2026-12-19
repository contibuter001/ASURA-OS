//! System tray (StatusNotifierWatcher / Host + dbusmenu).
//!
//! The daemon runs the watcher (or adopts an existing one), proxies each
//! StatusNotifierItem, resolves its icon, walks its dbusmenu tree, and streams
//! the lot to QML on the `tray` state topic.

use crate::{publish_frame, PublishFn, VariantValue};
use dbus::blocking::BlockingSender;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
pub const WATCHER_PATH: &str = "/StatusNotifierWatcher";
pub const WATCHER_IFACE: &str = "org.kde.StatusNotifierWatcher";
pub const ITEM_IFACE: &str = "org.kde.StatusNotifierItem";
pub const MENU_IFACE: &str = "com.canonical.dbusmenu";
pub const PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";
pub const TRAY_MENU_DEBOUNCE: Duration = Duration::from_millis(100);
pub const TRAY_ICON_TARGET: i32 = 24;
pub const ERR_UNKNOWN_PROPERTY: &str = "org.freedesktop.DBus.Error.UnknownProperty";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayPixmap {
    pub w: i32,
    pub h: i32,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayIconInput {
    pub status: String,
    pub icon_name: String,
    pub icon_theme_path: String,
    pub icon_pixmaps: Vec<TrayPixmap>,
    pub attention_name: String,
    pub attention_pixmaps: Vec<TrayPixmap>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayIcon {
    pub name: String,
    pub path: String,
    pub rgba: Option<Vec<u8>>,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TrayTooltip {
    #[serde(rename = "iconName", skip_serializing_if = "String::is_empty")]
    pub icon_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TrayMenuItem {
    pub id: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,
    pub enabled: bool,
    pub visible: bool,
    #[serde(rename = "toggleType", skip_serializing_if = "String::is_empty")]
    pub toggle_type: String,
    #[serde(rename = "toggleState", skip_serializing_if = "is_zero")]
    pub toggle_state: i32,
    #[serde(rename = "iconName", skip_serializing_if = "String::is_empty")]
    pub icon_name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TrayMenuItem>,
}

fn is_zero(v: &i32) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TrayItem {
    pub service: String,
    pub id: String,
    pub title: String,
    pub status: String,
    pub category: String,
    #[serde(rename = "iconName", skip_serializing_if = "String::is_empty")]
    pub icon_name: String,
    #[serde(rename = "iconPath", skip_serializing_if = "String::is_empty")]
    pub icon_path: String,
    pub tooltip: TrayTooltip,
    #[serde(rename = "itemIsMenu")]
    pub item_is_menu: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menu: Option<TrayMenuItem>,
}

/// Properties read from one item's `GetAll`.
#[derive(Clone, Debug, Default)]
pub struct TrayItemProperties {
    pub id: String,
    pub title: String,
    pub status: String,
    pub category: String,
    pub icon_name: String,
    pub icon_theme_path: String,
    pub icon_pixmaps: Vec<TrayPixmap>,
    pub attention_name: String,
    pub attention_pixmaps: Vec<TrayPixmap>,
    pub item_is_menu: bool,
    pub tooltip: TrayTooltip,
    pub menu_path: Option<String>,
}

/// Signal envelope used by the offline dispatcher.
#[derive(Clone, Debug, Default)]
pub struct TraySignal {
    pub name: String,
    pub sender: String,
    pub path: String,
    pub body: Vec<VariantValue>,
}

/// Seam over the session-bus operations the tray needs.
pub trait TrayBackend: Send + Sync {
    fn name_owner(&self, name: &str) -> String;
    fn get_item_props(&self, bus: &str, path: &str) -> Result<TrayItemProperties, String>;
    fn get_menu(&self, bus: &str, path: &str) -> Result<Option<TrayMenuItem>, String>;
    fn activate(&self, bus: &str, path: &str, x: i32, y: i32) -> Result<(), String>;
    fn secondary_activate(
        &self,
        bus: &str,
        path: &str,
        x: i32,
        y: i32,
    ) -> Result<(), String>;
    fn context_menu(&self, bus: &str, path: &str, x: i32, y: i32) -> Result<(), String>;
    fn scroll(
        &self,
        bus: &str,
        path: &str,
        delta: i32,
        orientation: &str,
    ) -> Result<(), String>;
    fn menu_event(
        &self,
        bus: &str,
        path: &str,
        id: i32,
        timestamp: u32,
    ) -> Result<(), String>;
    fn menu_about_to_show(&self, bus: &str, path: &str) -> Result<bool, String>;
    fn emit_watcher(&self, member: &str, arg: Option<&str>) -> Result<(), String>;
    fn adopt_existing_watcher(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Blocking runtime adapter over the session bus.
pub struct DbusTrayBackend {
    conn: Mutex<dbus::blocking::SyncConnection>,
}

impl DbusTrayBackend {
    pub fn connect_session_bus() -> Result<Self, String> {
        let conn = dbus::blocking::SyncConnection::new_session().map_err(|e| e.to_string())?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }
}

impl TrayBackend for DbusTrayBackend {
    fn name_owner(&self, name: &str) -> String {
        if name.is_empty() || name.starts_with(':') {
            return name.to_owned();
        }
        let Ok(conn) = self.conn.lock() else {
            return name.to_owned();
        };
        let proxy = conn.with_proxy(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            Duration::from_secs(5),
        );
        match proxy.method_call::<(String,), _, _, _>(
            "org.freedesktop.DBus",
            "GetNameOwner",
            (name,),
        ) {
            Ok((owner,)) => owner,
            Err(_) => name.to_owned(),
        }
    }

    fn get_item_props(&self, bus: &str, path: &str) -> Result<TrayItemProperties, String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(bus, path, Duration::from_secs(5));
        let (props,): (dbus::arg::PropMap,) = proxy
            .method_call(PROPS_IFACE, "GetAll", (ITEM_IFACE,))
            .map_err(|e| e.to_string())?;
        Ok(tray_props_from_propmap(&props))
    }

    fn get_menu(&self, bus: &str, path: &str) -> Result<Option<TrayMenuItem>, String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let msg = dbus::Message::new_method_call(bus, path, MENU_IFACE, "GetLayout")
            .map_err(|e| e.to_string())?
            .append3(0i32, -1i32, Vec::<String>::new());
        let reply = conn
            .send_with_reply_and_block(msg, Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        let mut iter = reply.iter_init();
        let _rev: u32 = iter.read().map_err(|e| e.to_string())?;
        let Some(layout) = iter.get_refarg() else {
            return Ok(None);
        };
        Ok(parse_menu_ref(&*layout))
    }

    fn activate(&self, bus: &str, path: &str, x: i32, y: i32) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(bus, path, Duration::from_secs(5));
        proxy
            .method_call::<(), _, _, _>(ITEM_IFACE, "Activate", (x, y))
            .map_err(|e| e.to_string())
    }

    fn secondary_activate(
        &self,
        bus: &str,
        path: &str,
        x: i32,
        y: i32,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(bus, path, Duration::from_secs(5));
        proxy
            .method_call::<(), _, _, _>(ITEM_IFACE, "SecondaryActivate", (x, y))
            .map_err(|e| e.to_string())
    }

    fn context_menu(&self, bus: &str, path: &str, x: i32, y: i32) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(bus, path, Duration::from_secs(5));
        proxy
            .method_call::<(), _, _, _>(ITEM_IFACE, "ContextMenu", (x, y))
            .map_err(|e| e.to_string())
    }

    fn scroll(
        &self,
        bus: &str,
        path: &str,
        delta: i32,
        orientation: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(bus, path, Duration::from_secs(5));
        proxy
            .method_call::<(), _, _, _>(ITEM_IFACE, "Scroll", (delta, orientation))
            .map_err(|e| e.to_string())
    }

    fn menu_event(
        &self,
        bus: &str,
        path: &str,
        id: i32,
        timestamp: u32,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(bus, path, Duration::from_secs(5));
        let data = dbus::arg::Variant(Box::new(0i32) as Box<dyn dbus::arg::RefArg>);
        proxy
            .method_call::<(), _, _, _>(MENU_IFACE, "Event", (id, "clicked", data, timestamp))
            .map_err(|e| e.to_string())
    }

    fn menu_about_to_show(&self, bus: &str, path: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(bus, path, Duration::from_secs(5));
        let (need,): (bool,) = proxy
            .method_call(MENU_IFACE, "AboutToShow", (0i32,))
            .map_err(|e| e.to_string())?;
        Ok(need)
    }

    fn emit_watcher(&self, member: &str, arg: Option<&str>) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let mut msg = dbus::Message::new_signal(WATCHER_PATH, WATCHER_IFACE, member)
            .map_err(|e| e.to_string())?;
        if let Some(a) = arg {
            msg.append_all((a,));
        }
        conn.channel().send(msg).map(|_| ()).map_err(|_| "send failed".to_owned())
    }

    fn adopt_existing_watcher(&self) -> Vec<String> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let proxy = conn.with_proxy(WATCHER_NAME, WATCHER_PATH, Duration::from_secs(5));
        let unique = conn.unique_name().to_string();
        let _ = proxy.method_call::<(), _, _, _>(
            WATCHER_IFACE,
            "RegisterStatusNotifierHost",
            (unique.as_str(),),
        );
        let result: Result<(dbus::arg::Variant<Vec<String>>,), dbus::Error> = proxy
            .method_call(PROPS_IFACE, "Get", (WATCHER_IFACE, "RegisteredStatusNotifierItems"));
        result.map(|(v,)| v.0).unwrap_or_default()
    }
}

fn arg_to_i64(v: &dyn dbus::arg::RefArg) -> Option<i64> {
    v.as_i64().or_else(|| v.as_u64().map(|u| u as i64))
}

fn arg_unwrap_variant<'a>(v: &'a dyn dbus::arg::RefArg) -> &'a dyn dbus::arg::RefArg {
    if v.arg_type() == dbus::arg::ArgType::Variant {
        if let Some(mut it) = v.as_iter() {
            if let Some(inner) = it.next() {
                return inner;
            }
        }
    }
    v
}

fn arg_to_variant_value(v: &dyn dbus::arg::RefArg) -> VariantValue {
    let v = arg_unwrap_variant(v);
    if let Some(s) = v.as_str() {
        return if v.arg_type() == dbus::arg::ArgType::ObjectPath {
            VariantValue::Path(s.to_owned())
        } else {
            VariantValue::String(s.to_owned())
        };
    }
    if v.arg_type() == dbus::arg::ArgType::Boolean {
        return VariantValue::Bool(v.as_u64().unwrap_or(0) != 0);
    }
    if let Some(u) = v.as_u64() {
        return VariantValue::UInt64(u);
    }
    if let Some(i) = v.as_i64() {
        return VariantValue::Int32(i as i32);
    }
    VariantValue::Other
}

fn parse_pixmaps_ref(v: &dyn dbus::arg::RefArg) -> Vec<TrayPixmap> {
    let mut out = Vec::new();
    let Some(rows) = v.as_iter() else {
        return out;
    };
    for row in rows {
        let Some(mut fields) = row.as_iter() else {
            continue;
        };
        let (Some(w), Some(h), Some(data_arg)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let (Some(w), Some(h)) = (arg_to_i64(w), arg_to_i64(h)) else {
            continue;
        };
        let mut data = Vec::new();
        if let Some(it) = data_arg.as_iter() {
            for b in it {
                if let Some(n) = arg_to_i64(b) {
                    data.push(n as u8);
                }
            }
        }
        out.push(TrayPixmap {
            w: w as i32,
            h: h as i32,
            data,
        });
    }
    out
}

fn parse_tooltip_ref(v: &dyn dbus::arg::RefArg) -> TrayTooltip {
    let Some(mut it) = v.as_iter() else {
        return TrayTooltip::default();
    };
    let name = it
        .next()
        .and_then(|a| a.as_str())
        .unwrap_or("")
        .to_owned();
    let _icon = it.next();
    let title = it
        .next()
        .and_then(|a| a.as_str())
        .unwrap_or("")
        .to_owned();
    let desc = it
        .next()
        .and_then(|a| a.as_str())
        .unwrap_or("")
        .to_owned();
    TrayTooltip {
        icon_name: name,
        title,
        description: desc,
    }
}

fn parse_menu_props_ref(v: &dyn dbus::arg::RefArg) -> BTreeMap<String, VariantValue> {
    let mut out = BTreeMap::new();
    let Some(mut it) = v.as_iter() else {
        return out;
    };
    while let (Some(key), Some(val)) = (it.next(), it.next()) {
        if let Some(k) = key.as_str() {
            out.insert(k.to_owned(), arg_to_variant_value(val));
        }
    }
    out
}

fn parse_menu_ref(v: &dyn dbus::arg::RefArg) -> Option<TrayMenuItem> {
    let v = arg_unwrap_variant(v);
    let mut fields = v.as_iter()?;
    let id = arg_to_i64(fields.next()?)? as i32;
    let props = parse_menu_props_ref(fields.next()?);
    let children_arg = fields.next()?;
    let mut node = menu_item_from_props(id, &props);
    if let Some(children) = children_arg.as_iter() {
        for child in children {
            if let Some(c) = parse_menu_ref(child) {
                node.children.push(c);
            }
        }
    }
    Some(node)
}

fn menu_item_from_props(id: i32, props: &BTreeMap<String, VariantValue>) -> TrayMenuItem {
    let string = |key: &str| {
        props
            .get(key)
            .and_then(VariantValue::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let enabled = props
        .get("enabled")
        .and_then(VariantValue::as_bool)
        .unwrap_or(true);
    let visible = props
        .get("visible")
        .and_then(VariantValue::as_bool)
        .unwrap_or(true);
    let toggle_state = props
        .get("toggle-state")
        .and_then(VariantValue::as_i32)
        .unwrap_or(0);
    TrayMenuItem {
        id,
        label: string("label"),
        kind: string("type"),
        enabled,
        visible,
        toggle_type: string("toggle-type"),
        toggle_state,
        icon_name: string("icon-name"),
        children: Vec::new(),
    }
}

fn tray_props_from_propmap(props: &dbus::arg::PropMap) -> TrayItemProperties {
    let string = |key: &str| {
        props
            .get(key)
            .and_then(|v| v.0.as_str())
            .unwrap_or("")
            .to_owned()
    };
    let boolv = |key: &str| {
        props
            .get(key)
            .map(|v| v.0.as_u64().unwrap_or(0) != 0)
            .unwrap_or(false)
    };
    let mut out = TrayItemProperties {
        id: string("Id"),
        title: string("Title"),
        status: string("Status"),
        category: string("Category"),
        icon_name: string("IconName"),
        icon_theme_path: string("IconThemePath"),
        attention_name: string("AttentionIconName"),
        item_is_menu: boolv("ItemIsMenu"),
        ..TrayItemProperties::default()
    };
    if let Some(v) = props.get("IconPixmap") {
        out.icon_pixmaps = parse_pixmaps_ref(&*v.0);
    }
    if let Some(v) = props.get("AttentionIconPixmap") {
        out.attention_pixmaps = parse_pixmaps_ref(&*v.0);
    }
    if let Some(v) = props.get("ToolTip") {
        out.tooltip = parse_tooltip_ref(&*v.0);
    }
    if let Some(v) = props.get("Menu") {
        if let Some(p) = v.0.as_str() {
            if !p.is_empty() {
                out.menu_path = Some(p.to_owned());
            }
        }
    }
    out
}

struct TrackedItem {
    key: String,
    bus_name: String,
    owner: String,
    path: String,
    menu_path: Option<String>,
    view: TrayItem,
}

struct TrayInner {
    items: HashMap<String, TrackedItem>,
    order: Vec<String>,
    is_watcher: bool,
    host_reg: bool,
}

/// The live tray watcher/host state.
pub struct TrayState {
    backend: Arc<dyn TrayBackend>,
    publisher: Option<PublishFn>,
    cache_dir: String,
    exists: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    inner: Mutex<TrayInner>,
}

impl TrayState {
    pub fn new(
        backend: Arc<dyn TrayBackend>,
        publisher: Option<PublishFn>,
        cache_dir: String,
        exists: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            backend,
            publisher,
            cache_dir,
            exists,
            inner: Mutex::new(TrayInner {
                items: HashMap::new(),
                order: Vec::new(),
                is_watcher: false,
                host_reg: false,
            }),
        })
    }

    pub fn default_cache_dir() -> String {
        let base = match std::env::var("XDG_CACHE_HOME") {
            Ok(v) if !v.is_empty() => v,
            _ => Path::new(&std::env::var("HOME").unwrap_or_default())
                .join(".cache")
                .to_string_lossy()
                .into_owned(),
        };
        Path::new(&base)
            .join("toren")
            .join("tray")
            .to_string_lossy()
            .into_owned()
    }

    /// Bring the watcher/host up: set whether we own the watcher name, emit
    /// host registration or adopt an existing watcher, and publish empty.
    pub fn initialize(&self, is_watcher: bool) {
        {
            if let Ok(mut g) = self.inner.lock() {
                g.is_watcher = is_watcher;
                g.host_reg = is_watcher;
            }
        }
        if is_watcher {
            let _ = self
                .backend
                .emit_watcher("StatusNotifierHostRegistered", None);
        } else {
            self.adopt_existing();
        }
        self.publish();
    }

    pub fn is_watcher(&self) -> bool {
        self.inner.lock().map(|g| g.is_watcher).unwrap_or(false)
    }

    pub fn adopt_existing(&self) {
        for svc in self.backend.adopt_existing_watcher() {
            self.add_item(&svc, "");
        }
    }

    pub fn service_list(&self) -> Vec<String> {
        self.inner
            .lock()
            .map(|g| g.order.clone())
            .unwrap_or_default()
    }

    pub fn item_count(&self) -> usize {
        self.inner.lock().map(|g| g.items.len()).unwrap_or(0)
    }

    pub fn item_snapshot(&self) -> Vec<TrayItem> {
        let Ok(g) = self.inner.lock() else {
            return Vec::new();
        };
        g.order
            .iter()
            .filter_map(|k| g.items.get(k).map(|it| it.view.clone()))
            .collect()
    }

    pub fn register_status_notifier_item(
        &self,
        service: &str,
        sender: &str,
    ) -> Result<(), String> {
        self.add_item(service, sender);
        Ok(())
    }

    pub fn register_status_notifier_host(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.host_reg = true;
        }
        let _ = self
            .backend
            .emit_watcher("StatusNotifierHostRegistered", None);
    }

    fn add_item(&self, service: &str, sender: &str) {
        let (bus_name, path) = parse_tray_service(service, sender);
        if bus_name.is_empty() {
            return;
        }
        let key = format!("{bus_name}{path}");
        let owner = self.backend.name_owner(&bus_name);
        let is_watcher = match self.inner.lock() {
            Ok(mut g) => {
                if g.items.contains_key(&key) {
                    return;
                }
                let view = TrayItem {
                    service: key.clone(),
                    ..TrayItem::default()
                };
                g.items.insert(
                    key.clone(),
                    TrackedItem {
                        key: key.clone(),
                        bus_name: bus_name.clone(),
                        owner,
                        path: path.clone(),
                        menu_path: None,
                        view,
                    },
                );
                g.order.push(key.clone());
                g.is_watcher
            }
            Err(_) => return,
        };
        if is_watcher {
            let _ = self
                .backend
                .emit_watcher("StatusNotifierItemRegistered", Some(service));
        }
        self.refresh_item(&key);
        self.refresh_menu(&key);
    }

    fn remove_item_by_service(&self, service: &str) {
        let (bus_name, path) = parse_tray_service(service, "");
        self.remove_key(&format!("{bus_name}{path}"));
    }

    fn remove_key(&self, key: &str) {
        let removed = match self.inner.lock() {
            Ok(mut g) => {
                let existed = g.items.remove(key).is_some();
                if existed {
                    g.order.retain(|k| k != key);
                }
                existed
            }
            Err(_) => false,
        };
        if removed {
            if self.is_watcher() {
                let _ =
                    self.backend
                        .emit_watcher("StatusNotifierItemUnregistered", Some(key));
            }
            self.publish();
        }
    }

    fn owner_lost(&self, name: &str) {
        let gone: Vec<String> = match self.inner.lock() {
            Ok(g) => g
                .items
                .iter()
                .filter(|(_, it)| it.bus_name == name || it.owner == name)
                .map(|(k, _)| k.clone())
                .collect(),
            Err(_) => Vec::new(),
        };
        for key in gone {
            self.remove_key(&key);
        }
    }

    fn refresh_item(&self, key: &str) {
        let (bus_name, path) = match self.inner.lock() {
            Ok(g) => match g.items.get(key) {
                Some(it) => (it.bus_name.clone(), it.path.clone()),
                None => return,
            },
            Err(_) => return,
        };
        let Ok(props) = self.backend.get_item_props(&bus_name, &path) else {
            return;
        };
        let icon = resolve_tray_icon(
            &TrayIconInput {
                status: props.status.clone(),
                icon_name: props.icon_name.clone(),
                icon_theme_path: props.icon_theme_path.clone(),
                icon_pixmaps: props.icon_pixmaps.clone(),
                attention_name: props.attention_name.clone(),
                attention_pixmaps: props.attention_pixmaps.clone(),
            },
            &*self.exists,
        );
        let mut icon_path = icon.path.clone();
        if let Some(rgba) = &icon.rgba {
            if let Some(png) = rgba_to_png(rgba, icon.w, icon.h) {
                let dest = Path::new(&self.cache_dir)
                    .join(format!("icon-{}.png", sanitize_key(key)))
                    .to_string_lossy()
                    .into_owned();
                if let Some(parent) = Path::new(&dest).parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if fs::write(&dest, png).is_ok() {
                    icon_path = dest;
                }
            }
        }
        let Ok(mut g) = self.inner.lock() else {
            return;
        };
        let Some(it) = g.items.get_mut(key) else {
            return;
        };
        it.view.id = props.id;
        it.view.title = props.title;
        it.view.status = props.status;
        it.view.category = props.category;
        it.view.item_is_menu = props.item_is_menu;
        it.view.tooltip = props.tooltip;
        it.view.icon_name = icon.name;
        it.view.icon_path = icon_path;
        if let Some(mp) = props.menu_path {
            it.menu_path = Some(mp);
        }
        drop(g);
        self.publish();
    }

    fn refresh_menu(&self, key: &str) {
        let (bus, mp) = match self.inner.lock() {
            Ok(g) => match g.items.get(key) {
                Some(it) => (it.bus_name.clone(), it.menu_path.clone()),
                None => return,
            },
            Err(_) => return,
        };
        let Some(mp) = mp else {
            return;
        };
        let Ok(menu) = self.backend.get_menu(&bus, &mp) else {
            return;
        };
        if let Ok(mut g) = self.inner.lock() {
            if let Some(it) = g.items.get_mut(key) {
                it.view.menu = menu;
            }
        }
        self.publish();
    }

    /// Coalesce menu refreshes after the debounce window.
    pub fn schedule_menu(self: &Arc<Self>, key: &str) {
        let key = key.to_owned();
        let state = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(TRAY_MENU_DEBOUNCE);
            state.refresh_menu(&key);
        });
    }

    pub fn dispatch_signal(self: &Arc<Self>, sig: &TraySignal) {
        if sig.name == "org.freedesktop.DBus.NameOwnerChanged" && sig.body.len() == 3 {
            if let (Some(name), Some(new_owner)) =
                (sig.body[0].as_str(), sig.body[2].as_str())
            {
                if !name.is_empty() && new_owner.is_empty() {
                    self.owner_lost(name);
                }
            }
            return;
        }
        if let Some(rest) = sig.name.strip_prefix(&format!("{WATCHER_IFACE}.StatusNotifierItem")) {
            if sig.body.is_empty() {
                return;
            }
            let Some(svc) = sig.body[0].as_str() else {
                return;
            };
            if rest == "Unregistered" {
                self.remove_item_by_service(svc);
            } else if rest == "Registered" {
                self.add_item(svc, "");
            }
            return;
        }
        if sig.name.starts_with(&format!("{ITEM_IFACE}.")) {
            if let Some(key) = self.item_key_by_sender(&sig.sender) {
                if sig.name.ends_with("NewMenu") {
                    self.schedule_menu(&key);
                } else {
                    self.refresh_item(&key);
                }
            }
            return;
        }
        if sig.name.starts_with(&format!("{MENU_IFACE}.")) {
            if let Some(key) = self.item_key_by_sender(&sig.sender) {
                self.schedule_menu(&key);
            }
        }
    }

    fn item_key_by_sender(&self, sender: &str) -> Option<String> {
        let g = self.inner.lock().ok()?;
        g.items
            .values()
            .find(|it| it.owner == sender || it.bus_name == sender)
            .map(|it| it.key.clone())
    }

    fn item_coords(&self, service: &str) -> Result<(String, String), String> {
        let g = self.inner.lock().map_err(|_| "tray lock poisoned".to_owned())?;
        let it = g
            .items
            .get(service)
            .ok_or_else(|| format!("no tray item {service}"))?;
        Ok((it.bus_name.clone(), it.path.clone()))
    }

    fn menu_coords(&self, service: &str) -> Result<(String, String), String> {
        let g = self.inner.lock().map_err(|_| "tray lock poisoned".to_owned())?;
        let it = g
            .items
            .get(service)
            .ok_or_else(|| format!("no tray item {service}"))?;
        match &it.menu_path {
            Some(p) if !p.is_empty() => Ok((it.bus_name.clone(), p.clone())),
            _ => Err(format!("no menu for {service}")),
        }
    }

    pub fn activate(&self, service: &str, x: i32, y: i32) -> Result<(), String> {
        let (bus, path) = self.item_coords(service)?;
        self.backend.activate(&bus, &path, x, y)
    }

    pub fn secondary_activate(&self, service: &str, x: i32, y: i32) -> Result<(), String> {
        let (bus, path) = self.item_coords(service)?;
        self.backend.secondary_activate(&bus, &path, x, y)
    }

    pub fn context_menu(&self, service: &str, x: i32, y: i32) -> Result<(), String> {
        let (bus, path) = self.item_coords(service)?;
        self.backend.context_menu(&bus, &path, x, y)
    }

    pub fn scroll(
        &self,
        service: &str,
        delta: i32,
        orientation: &str,
    ) -> Result<(), String> {
        let (bus, path) = self.item_coords(service)?;
        let orientation = if orientation.is_empty() {
            "vertical"
        } else {
            orientation
        };
        self.backend.scroll(&bus, &path, delta, orientation)
    }

    pub fn menu_event(&self, service: &str, id: i32) -> Result<(), String> {
        let (bus, path) = self.menu_coords(service)?;
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0) as u32;
        self.backend.menu_event(&bus, &path, id, timestamp)
    }

    pub fn about_to_show(&self, service: &str) -> Result<(), String> {
        let (bus, path) = self.menu_coords(service)?;
        let _ = self.backend.menu_about_to_show(&bus, &path);
        self.refresh_menu(service);
        Ok(())
    }

    /// Watcher property `Get`.
    pub fn get_property(&self, iface: &str, prop: &str) -> Result<VariantValue, String> {
        if iface != WATCHER_IFACE {
            return Err(ERR_UNKNOWN_PROPERTY.into());
        }
        match prop {
            "RegisteredStatusNotifierItems" => {
                Ok(VariantValue::StringArray(self.service_list()))
            }
            "IsStatusNotifierHostRegistered" => {
                let host = self.inner.lock().map(|g| g.host_reg).unwrap_or(false);
                Ok(VariantValue::Bool(host))
            }
            "ProtocolVersion" => Ok(VariantValue::Int32(0)),
            _ => Err(ERR_UNKNOWN_PROPERTY.into()),
        }
    }

    /// Watcher property `GetAll`.
    pub fn get_all(&self, iface: &str) -> BTreeMap<String, VariantValue> {
        let mut out = BTreeMap::new();
        if iface != WATCHER_IFACE {
            return out;
        }
        let host = self.inner.lock().map(|g| g.host_reg).unwrap_or(false);
        out.insert(
            "RegisteredStatusNotifierItems".into(),
            VariantValue::StringArray(self.service_list()),
        );
        out.insert(
            "IsStatusNotifierHostRegistered".into(),
            VariantValue::Bool(host),
        );
        out.insert("ProtocolVersion".into(), VariantValue::Int32(0));
        out
    }

    pub fn publish(&self) {
        let items = self.item_snapshot();
        let frame = serde_json::json!({ "items": items });
        if let Ok(bytes) = serde_json::to_vec(&frame) {
            publish_frame(&self.publisher, bytes);
        }
    }
}

/// Icon precedence chain: per-item themed path, theme name, nearest pixmap
/// converted ARGB32 to RGBA, then the generic executable icon. When the item
/// needs attention, its attention icon is preferred.
pub fn resolve_tray_icon(input: &TrayIconInput, exists: &dyn Fn(&str) -> bool) -> TrayIcon {
    let mut name = input.icon_name.as_str();
    let mut pixmaps: &[TrayPixmap] = &input.icon_pixmaps;
    if input.status == "NeedsAttention" {
        if !input.attention_name.is_empty() {
            name = &input.attention_name;
        }
        if !input.attention_pixmaps.is_empty() {
            pixmaps = &input.attention_pixmaps;
        }
    }
    if !name.is_empty() {
        if !input.icon_theme_path.is_empty() {
            for ext in ["png", "svg", "xpm"] {
                let p = Path::new(&input.icon_theme_path)
                    .join(format!("{name}.{ext}"))
                    .to_string_lossy()
                    .into_owned();
                if exists(&p) {
                    return TrayIcon {
                        path: p,
                        ..TrayIcon::default()
                    };
                }
            }
        }
        return TrayIcon {
            name: name.to_owned(),
            ..TrayIcon::default()
        };
    }
    if let Some(best) = select_best_pixmap(pixmaps, TRAY_ICON_TARGET) {
        return TrayIcon {
            rgba: Some(argb_to_rgba(&best.data)),
            w: best.w,
            h: best.h,
            ..TrayIcon::default()
        };
    }
    TrayIcon {
        name: "application-x-executable-symbolic".into(),
        ..TrayIcon::default()
    }
}

/// Pick the pixmap whose dimensions are closest to `target`, skipping any
/// whose byte length cannot hold its claimed size.
pub fn select_best_pixmap(pixmaps: &[TrayPixmap], target: i32) -> Option<&TrayPixmap> {
    let mut best: Option<&TrayPixmap> = None;
    let mut best_score = 0i64;
    for p in pixmaps {
        if p.w <= 0 || p.h <= 0 {
            continue;
        }
        let Some(need) = (p.w as i64)
            .checked_mul(p.h as i64)
            .and_then(|v| v.checked_mul(4))
        else {
            continue;
        };
        if (p.data.len() as i64) < need {
            continue;
        }
        let score = (p.w as i64 - target as i64).abs() + (p.h as i64 - target as i64).abs();
        if best.is_none() || score < best_score {
            best = Some(p);
            best_score = score;
        }
    }
    best
}

/// Rewrite ARGB32 (network order: A,R,G,B) as RGBA (R,G,B,A).
pub fn argb_to_rgba(argb: &[u8]) -> Vec<u8> {
    let mut rgba = vec![0u8; argb.len()];
    let mut i = 0;
    while i + 3 < argb.len() {
        rgba[i] = argb[i + 1];
        rgba[i + 1] = argb[i + 2];
        rgba[i + 2] = argb[i + 3];
        rgba[i + 3] = argb[i];
        i += 4;
    }
    rgba
}

/// Split a registration string into a bus name and object path.
pub fn parse_tray_service(service: &str, sender: &str) -> (String, String) {
    if service.is_empty() {
        return (sender.to_owned(), "/StatusNotifierItem".into());
    }
    if service.starts_with('/') {
        return (sender.to_owned(), service.to_owned());
    }
    if let Some(i) = service.find('/') {
        return (service[..i].to_owned(), service[i..].to_owned());
    }
    (service.to_owned(), "/StatusNotifierItem".into())
}

pub fn sanitize_key(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '/' | ':' | '.' => '_',
            other => other,
        })
        .collect()
}

/// Encode an RGBA buffer as a PNG using stored DEFLATE blocks (no external
/// image codec dependency).
pub fn rgba_to_png(rgba: &[u8], w: i32, h: i32) -> Option<Vec<u8>> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let w = w as usize;
    let h = h as usize;
    let need = w.checked_mul(h)?.checked_mul(4)?;
    if rgba.len() < need {
        return None;
    }
    let mut raw = Vec::with_capacity(h * (1 + w * 4));
    for y in 0..h {
        raw.push(0); // filter type None
        let start = y * w * 4;
        raw.extend_from_slice(&rgba[start..start + w * 4]);
    }
    let mut zlib = Vec::with_capacity(raw.len() + 16);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let chunks: Vec<&[u8]> = if raw.is_empty() {
        vec![&[]]
    } else {
        raw.chunks(65_535).collect()
    };
    for (idx, chunk) in chunks.iter().enumerate() {
        let last = idx + 1 == chunks.len();
        zlib.push(if last { 0x01 } else { 0x00 });
        let len = chunk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    push_png_chunk(&mut out, b"IDAT", &zlib);
    push_png_chunk(&mut out, b"IEND", &[]);
    Some(out)
}

fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argb_to_rgba_table() {
        let input = [1, 2, 3, 4, 5, 6, 7, 8];
        let want = [2, 3, 4, 1, 6, 7, 8, 5];
        assert_eq!(argb_to_rgba(&input), want);
    }

    #[test]
    fn select_best_pixmap_closest_and_rejects_invalid() {
        let px = |w: i32, h: i32| TrayPixmap {
            w,
            h,
            data: vec![0u8; (w * h * 4) as usize],
        };
        let pixmaps = vec![px(16, 16), px(32, 32), px(22, 22), px(48, 48)];
        let best = select_best_pixmap(&pixmaps, 24).unwrap();
        assert_eq!(best.w, 22);
        let invalid = vec![
            TrayPixmap {
                w: 24,
                h: 24,
                data: vec![1, 2, 3],
            },
            TrayPixmap {
                w: 0,
                h: 0,
                data: Vec::new(),
            },
        ];
        assert!(select_best_pixmap(&invalid, 24).is_none());
        assert!(select_best_pixmap(&[], 24).is_none());
    }

    #[test]
    fn resolve_tray_icon_precedence_and_attention() {
        let none = |_p: &str| false;
        let got = resolve_tray_icon(
            &TrayIconInput {
                icon_name: "app".into(),
                icon_theme_path: "/icons".into(),
                ..TrayIconInput::default()
            },
            &|p| p == "/icons/app.png",
        );
        assert_eq!(got.path, "/icons/app.png");
        assert!(got.name.is_empty());

        let got = resolve_tray_icon(
            &TrayIconInput {
                icon_name: "app".into(),
                icon_theme_path: "/icons".into(),
                ..TrayIconInput::default()
            },
            &none,
        );
        assert_eq!(got.name, "app");
        assert!(got.path.is_empty());

        let got = resolve_tray_icon(
            &TrayIconInput {
                icon_name: "app".into(),
                ..TrayIconInput::default()
            },
            &none,
        );
        assert_eq!(got.name, "app");

        let px = TrayPixmap {
            w: 2,
            h: 1,
            data: vec![1, 2, 3, 4, 5, 6, 7, 8],
        };
        let got = resolve_tray_icon(
            &TrayIconInput {
                icon_pixmaps: vec![px],
                ..TrayIconInput::default()
            },
            &none,
        );
        assert_eq!(got.w, 2);
        assert_eq!(got.rgba.unwrap(), vec![2, 3, 4, 1, 6, 7, 8, 5]);

        assert_eq!(
            resolve_tray_icon(&TrayIconInput::default(), &none).name,
            "application-x-executable-symbolic"
        );

        let got = resolve_tray_icon(
            &TrayIconInput {
                status: "NeedsAttention".into(),
                icon_name: "app".into(),
                attention_name: "urgent".into(),
                ..TrayIconInput::default()
            },
            &none,
        );
        assert_eq!(got.name, "urgent");

        let apx = TrayPixmap {
            w: 1,
            h: 1,
            data: vec![9, 8, 7, 6],
        };
        let got = resolve_tray_icon(
            &TrayIconInput {
                status: "NeedsAttention".into(),
                attention_pixmaps: vec![apx],
                ..TrayIconInput::default()
            },
            &none,
        );
        assert_eq!(got.rgba.unwrap(), vec![8, 7, 6, 9]);
    }

    #[test]
    fn parse_tray_service_cases() {
        let cases = [
            (":1.42", "", ":1.42", "/StatusNotifierItem"),
            ("", ":1.7", ":1.7", "/StatusNotifierItem"),
            ("/org/x/Item", ":1.9", ":1.9", "/org/x/Item"),
            (
                ":1.5/org/ayatana/NotificationItem/x",
                "",
                ":1.5",
                "/org/ayatana/NotificationItem/x",
            ),
        ];
        for (svc, sender, want_bus, want_path) in cases {
            let (bus, path) = parse_tray_service(svc, sender);
            assert_eq!((bus.as_str(), path.as_str()), (want_bus, want_path));
        }
    }

    #[test]
    fn rgba_to_png_is_valid_png_framing() {
        let rgba = vec![10, 20, 30, 255, 40, 50, 60, 128];
        let png = rgba_to_png(&rgba, 2, 1).unwrap();
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        // Check IHDR width/height and IEND chunk.
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[16..20], &2u32.to_be_bytes());
        assert_eq!(&png[20..24], &1u32.to_be_bytes());
        assert!(png.windows(4).any(|w| w == b"IEND"));
        assert!(rgba_to_png(&[0; 3], 1, 1).is_none());
        assert!(rgba_to_png(&[], 0, 1).is_none());
    }

    struct FakeTrayBackend {
        props: Mutex<BTreeMap<String, TrayItemProperties>>,
        menus: Mutex<BTreeMap<String, TrayMenuItem>>,
        calls: Mutex<Vec<String>>,
        emitted: Mutex<Vec<(String, Option<String>)>>,
    }

    impl FakeTrayBackend {
        fn new() -> Self {
            Self {
                props: Mutex::new(BTreeMap::new()),
                menus: Mutex::new(BTreeMap::new()),
                calls: Mutex::new(Vec::new()),
                emitted: Mutex::new(Vec::new()),
            }
        }
    }

    impl TrayBackend for FakeTrayBackend {
        fn name_owner(&self, name: &str) -> String {
            name.to_owned()
        }
        fn get_item_props(&self, bus: &str, path: &str) -> Result<TrayItemProperties, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("props {bus}{path}"));
            Ok(self
                .props
                .lock()
                .unwrap()
                .get(&format!("{bus}{path}"))
                .cloned()
                .unwrap_or_default())
        }
        fn get_menu(&self, bus: &str, path: &str) -> Result<Option<TrayMenuItem>, String> {
            self.calls.lock().unwrap().push(format!("menu {bus}{path}"));
            Ok(self.menus.lock().unwrap().get(&format!("{bus}{path}")).cloned())
        }
        fn activate(&self, bus: &str, path: &str, x: i32, y: i32) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("activate {bus}{path} {x} {y}"));
            Ok(())
        }
        fn secondary_activate(
            &self,
            bus: &str,
            path: &str,
            x: i32,
            y: i32,
        ) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("secondary {bus}{path} {x} {y}"));
            Ok(())
        }
        fn context_menu(&self, bus: &str, path: &str, x: i32, y: i32) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("context {bus}{path} {x} {y}"));
            Ok(())
        }
        fn scroll(
            &self,
            bus: &str,
            path: &str,
            delta: i32,
            orientation: &str,
        ) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("scroll {bus}{path} {delta} {orientation}"));
            Ok(())
        }
        fn menu_event(
            &self,
            bus: &str,
            path: &str,
            id: i32,
            _timestamp: u32,
        ) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("event {bus}{path} {id}"));
            Ok(())
        }
        fn menu_about_to_show(&self, bus: &str, path: &str) -> Result<bool, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("about {bus}{path}"));
            Ok(true)
        }
        fn emit_watcher(&self, member: &str, arg: Option<&str>) -> Result<(), String> {
            self.emitted
                .lock()
                .unwrap()
                .push((member.to_owned(), arg.map(str::to_owned)));
            Ok(())
        }
    }

    #[test]
    fn tray_lifecycle_and_actions_with_fake_backend() {
        let backend = Arc::new(FakeTrayBackend::new());
        let mut props = TrayItemProperties {
            id: "app-id".into(),
            title: "App".into(),
            status: "Active".into(),
            category: "ApplicationStatus".into(),
            icon_name: "app".into(),
            item_is_menu: false,
            tooltip: TrayTooltip {
                title: "Tip".into(),
                ..TrayTooltip::default()
            },
            menu_path: Some("/Menu".into()),
            ..TrayItemProperties::default()
        };
        props.menu_path = Some("/Menu".into());
        backend
            .props
            .lock()
            .unwrap()
            .insert(":1.5/StatusNotifierItem".into(), props);
        let mut menu = TrayMenuItem {
            id: 0,
            label: "Root".into(),
            enabled: true,
            visible: true,
            ..TrayMenuItem::default()
        };
        menu.children.push(TrayMenuItem {
            id: 5,
            label: "Quit".into(),
            kind: "standard".into(),
            enabled: true,
            visible: true,
            ..TrayMenuItem::default()
        });
        backend
            .menus
            .lock()
            .unwrap()
            .insert(":1.5/Menu".into(), menu);

        let frames = Arc::new(Mutex::new(Vec::new()));
        let frames2 = frames.clone();
        let sink: PublishFn = Arc::new(move |f| frames2.lock().unwrap().push(f));
        let tmp = std::env::temp_dir().join(format!(
            "toren-tray-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let state = TrayState::new(
            backend.clone(),
            Some(sink),
            tmp.to_string_lossy().into_owned(),
            Arc::new(|_| false),
        );
        state.initialize(true);
        assert!(state.is_watcher());
        assert!(state.service_list().is_empty());
        assert_eq!(
            state.get_property(WATCHER_IFACE, "ProtocolVersion").unwrap(),
            VariantValue::Int32(0)
        );
        assert_eq!(
            state.get_property(WATCHER_IFACE, "Nope").unwrap_err(),
            ERR_UNKNOWN_PROPERTY
        );
        assert_eq!(
            state.get_property("other.iface", "ProtocolVersion").unwrap_err(),
            ERR_UNKNOWN_PROPERTY
        );

        state.register_status_notifier_item(":1.5", ":1.5").unwrap();
        assert_eq!(state.service_list(), vec![":1.5/StatusNotifierItem"]);
        let snap = state.item_snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].service, ":1.5/StatusNotifierItem");
        assert_eq!(snap[0].id, "app-id");
        assert_eq!(snap[0].icon_name, "app");
        assert_eq!(snap[0].menu.as_ref().unwrap().children[0].id, 5);

        // Duplicate registration is ignored.
        state.register_status_notifier_item(":1.5", ":1.5").unwrap();
        assert_eq!(state.item_count(), 1);

        state.activate(":1.5/StatusNotifierItem", 10, 20).unwrap();
        state
            .secondary_activate(":1.5/StatusNotifierItem", 11, 21)
            .unwrap();
        state.context_menu(":1.5/StatusNotifierItem", 12, 22).unwrap();
        state
            .scroll(":1.5/StatusNotifierItem", -3, "")
            .unwrap();
        state.menu_event(":1.5/StatusNotifierItem", 5).unwrap();
        state.about_to_show(":1.5/StatusNotifierItem").unwrap();
        let calls = backend.calls.lock().unwrap();
        assert!(calls.iter().any(|c| c == "activate :1.5/StatusNotifierItem 10 20"));
        assert!(calls.iter().any(|c| c == "secondary :1.5/StatusNotifierItem 11 21"));
        assert!(calls.iter().any(|c| c == "context :1.5/StatusNotifierItem 12 22"));
        assert!(calls.iter().any(|c| c == "scroll :1.5/StatusNotifierItem -3 vertical"));
        assert!(calls.iter().any(|c| c == "event :1.5/Menu 5"));
        assert!(calls.iter().any(|c| c == "about :1.5/Menu"));
        drop(calls);

        // Signal dispatch: item signal refreshes, owner loss removes.
        Arc::clone(&state).dispatch_signal(&TraySignal {
            name: format!("{ITEM_IFACE}.NewTitle"),
            sender: ":1.5".into(),
            ..TraySignal::default()
        });
        Arc::clone(&state).dispatch_signal(&TraySignal {
            name: "org.freedesktop.DBus.NameOwnerChanged".into(),
            body: vec![
                VariantValue::String(":1.5".into()),
                VariantValue::String(":1.5".into()),
                VariantValue::String(String::new()),
            ],
            ..TraySignal::default()
        });
        assert_eq!(state.item_count(), 0);
        assert!(state.service_list().is_empty());
        let frames = frames.lock().unwrap();
        assert!(!frames.is_empty());
        let last: serde_json::Value = serde_json::from_slice(frames.last().unwrap()).unwrap();
        assert_eq!(last["items"], serde_json::json!([]));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn tray_unknown_item_errors() {
        let backend = Arc::new(FakeTrayBackend::new());
        let state = TrayState::new(backend, None, String::new(), Arc::new(|_| false));
        assert_eq!(state.activate("x", 0, 0).unwrap_err(), "no tray item x");
        assert_eq!(state.menu_event("x", 0).unwrap_err(), "no tray item x");
        assert_eq!(state.about_to_show("x").unwrap_err(), "no tray item x");
    }
}
