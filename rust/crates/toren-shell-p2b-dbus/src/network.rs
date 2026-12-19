//! NetworkManager integration.
//!
//! Reads Wi-Fi radio state, the active connection, scanned access points, saved
//! WireGuard tunnels, and global DNS over the system bus. Frames go out on the
//! `network` topic. D-Bus, process, and filesystem seams are injectable so unit
//! tests never touch NetworkManager or the live helper.

use crate::{publish_frame, PublishFn};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::env;
use std::net::IpAddr;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const NM_BUS_NAME: &str = "org.freedesktop.NetworkManager";
pub const NM_PATH: &str = "/org/freedesktop/NetworkManager";
pub const NM_IFACE: &str = "org.freedesktop.NetworkManager";
pub const NM_SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
pub const NM_SETTINGS_IFACE: &str = "org.freedesktop.NetworkManager.Settings";
pub const NM_DEVICE_IFACE: &str = "org.freedesktop.NetworkManager.Device";
pub const NM_WIRELESS_IFACE: &str = "org.freedesktop.NetworkManager.Device.Wireless";
pub const NM_AP_IFACE: &str = "org.freedesktop.NetworkManager.AccessPoint";
pub const NM_ACTIVE_IFACE: &str = "org.freedesktop.NetworkManager.Connection.Active";
pub const NM_SETT_CONN_IFACE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
pub const NM_PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";

pub const NM_DEVICE_ETHERNET: u32 = 1;
pub const NM_DEVICE_WIFI: u32 = 2;

pub const CLOUDFLARE_DNS_SERVERS: &[&str] = &[
    "1.1.1.1",
    "1.0.0.1",
    "2606:4700:4700::1111",
    "2606:4700:4700::1001",
];
pub const GOOGLE_DNS_SERVERS: &[&str] = &[
    "8.8.8.8",
    "8.8.4.4",
    "2001:4860:4860::8888",
    "2001:4860:4860::8844",
];

/// One access point flattened to the fields the reveal renders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApInfo {
    pub ssid: String,
    pub strength: i32,
    pub security: String,
    pub bssid: String,
    pub frequency: i32,
    pub saved: bool,
    pub active: bool,
    pub autoconnect: bool,
}

/// One stored NetworkManager profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedConn {
    pub path: String,
    pub uuid: String,
    pub id: String,
    pub typ: String,
    pub ssid: String,
    pub autoconnect: bool,
}

/// Nested NetworkManager settings dict used by connect/update helpers.
pub type NmSettings = HashMap<String, HashMap<String, NmSettingValue>>;

#[derive(Clone, Debug, PartialEq)]
pub enum NmSettingValue {
    String(String),
    Bool(bool),
    Bytes(Vec<u8>),
    Other,
}

impl NmSettingValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            NmSettingValue::String(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            NmSettingValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            NmSettingValue::Bytes(b) => Some(b),
            _ => None,
        }
    }
}

/// Seam over NetworkManager, the DNS helper, and nmcli.
pub trait NetworkBackend: Send + Sync {
    fn wireless_enabled(&self) -> bool;
    fn set_wireless_enabled(&self, enabled: bool) -> Result<(), String>;
    fn device_of_type(&self, dev_type: u32) -> Option<String>;
    fn device_state(&self, path: &str) -> u32;
    fn access_points(&self, wifi_dev: &str) -> Vec<(String, ApInfo)>;
    fn active_access_point(&self, wifi_dev: &str) -> String;
    fn saved_connections(&self) -> Vec<SavedConn>;
    fn active_connections(&self) -> HashMap<String, String>;
    fn global_dns_servers(&self) -> Vec<String>;
    fn request_scan(&self, wifi_dev: &str) -> Result<(), String>;
    fn disconnect_wifi(&self, wifi_dev: &str) -> Result<(), String>;
    fn activate_connection(
        &self,
        conn: &str,
        device: &str,
        specific: &str,
    ) -> Result<String, String>;
    fn add_and_activate(
        &self,
        settings: &NmSettings,
        device: &str,
        specific: &str,
    ) -> Result<(String, String), String>;
    fn wait_for_activation(&self, active: &str) -> Result<(), String>;
    fn get_settings(&self, conn: &str) -> Result<NmSettings, String>;
    fn update_settings(&self, conn: &str, settings: &NmSettings) -> Result<(), String>;
    fn delete_connection(&self, conn: &str) -> Result<(), String>;
    fn connection_by_uuid(&self, uuid: &str) -> Result<String, String>;
    fn deactivate_connection(&self, active: &str) -> Result<(), String>;
    fn set_dns(&self, provider: &str, servers: &[String]) -> Result<(), String>;
    fn wg_import(&self, path: &str) -> Result<(), String>;
}

/// Runtime adapter. Tests never construct this against a live bus.
pub struct DbusNetwork {
    conn: Mutex<dbus::blocking::SyncConnection>,
}

impl DbusNetwork {
    pub fn connect_system_bus() -> Result<Self, String> {
        let conn = dbus::blocking::SyncConnection::new_system().map_err(|e| e.to_string())?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn get_prop(
        &self,
        path: &str,
        iface: &str,
        name: &str,
    ) -> Option<dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>> {
        let conn = self.conn.lock().ok()?;
        let proxy = conn.with_proxy(NM_BUS_NAME, path, Duration::from_secs(5));
        let (v,): (dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>,) = proxy
            .method_call(NM_PROPS_IFACE, "Get", (iface, name))
            .ok()?;
        Some(v)
    }

    fn object_paths(&self, path: &str, iface: &str, method: &str) -> Vec<String> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let proxy = conn.with_proxy(NM_BUS_NAME, path, Duration::from_secs(5));
        let result: Result<(Vec<dbus::Path<'static>>,), dbus::Error> =
            proxy.method_call(iface, method, ());
        result
            .map(|(paths,)| paths.into_iter().map(|p| p.to_string()).collect())
            .unwrap_or_default()
    }

    fn settings_to_nm(raw: HashMap<String, HashMap<String, dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>>>) -> NmSettings {
        let mut out = HashMap::new();
        for (group, keys) in raw {
            let mut mapped = HashMap::new();
            for (k, v) in keys {
                mapped.insert(k, variant_to_setting(&*v.0));
            }
            out.insert(group, mapped);
        }
        out
    }
}

fn dict_lookup<'a>(
    v: &'a dyn dbus::arg::RefArg,
    key: &str,
) -> Option<&'a dyn dbus::arg::RefArg> {
    let mut it = v.as_iter()?;
    while let (Some(k), Some(val)) = (it.next(), it.next()) {
        if k.as_str() == Some(key) {
            if val.arg_type() == dbus::arg::ArgType::Variant {
                if let Some(mut inner) = val.as_iter() {
                    return inner.next();
                }
            }
            return Some(val);
        }
    }
    None
}

fn dns_servers_from_global_config(v: &dyn dbus::arg::RefArg) -> Vec<String> {
    let Some(domains) = dict_lookup(v, "domains") else {
        return Vec::new();
    };
    let Some(default_domain) = dict_lookup(domains, "*") else {
        return Vec::new();
    };
    let Some(servers) = dict_lookup(default_domain, "servers") else {
        return Vec::new();
    };
    let Some(it) = servers.as_iter() else {
        return Vec::new();
    };
    it.filter_map(|item| item.as_str().map(str::to_owned)).collect()
}

fn variant_to_setting(v: &dyn dbus::arg::RefArg) -> NmSettingValue {
    if let Some(s) = v.as_str() {
        return NmSettingValue::String(s.to_owned());
    }
    if v.arg_type() == dbus::arg::ArgType::Boolean {
        return NmSettingValue::Bool(v.as_u64().unwrap_or(0) != 0);
    }
    if let Some(it) = v.as_iter() {
        let mut bytes = Vec::new();
        let mut only_bytes = true;
        for item in it {
            if let Some(n) = item.as_u64() {
                bytes.push(n as u8);
            } else {
                only_bytes = false;
                break;
            }
        }
        if only_bytes && !bytes.is_empty() {
            return NmSettingValue::Bytes(bytes);
        }
    }
    NmSettingValue::Other
}

fn setting_to_variant(v: &NmSettingValue) -> dbus::arg::Variant<Box<dyn dbus::arg::RefArg>> {
    match v {
        NmSettingValue::String(s) => dbus::arg::Variant(Box::new(s.clone())),
        NmSettingValue::Bool(b) => dbus::arg::Variant(Box::new(*b)),
        NmSettingValue::Bytes(b) => dbus::arg::Variant(Box::new(b.clone())),
        NmSettingValue::Other => dbus::arg::Variant(Box::new(0u32)),
    }
}

fn nm_to_dbus(
    settings: &NmSettings,
) -> HashMap<String, HashMap<String, dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>>> {
    let mut out = HashMap::new();
    for (group, keys) in settings {
        let mut mapped = HashMap::new();
        for (k, v) in keys {
            mapped.insert(k.clone(), setting_to_variant(v));
        }
        out.insert(group.clone(), mapped);
    }
    out
}

impl NetworkBackend for DbusNetwork {
    fn wireless_enabled(&self) -> bool {
        self.get_prop(NM_PATH, NM_IFACE, "WirelessEnabled")
            .and_then(|v| v.0.as_u64())
            .map(|n| n != 0)
            .unwrap_or(false)
    }
    fn set_wireless_enabled(&self, enabled: bool) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(NM_BUS_NAME, NM_PATH, Duration::from_secs(5));
        proxy
            .method_call::<(), _, _, _>(
                NM_PROPS_IFACE,
                "Set",
                (NM_IFACE, "WirelessEnabled", dbus::arg::Variant(enabled)),
            )
            .map_err(|e| e.to_string())
    }
    fn device_of_type(&self, dev_type: u32) -> Option<String> {
        for path in self.object_paths(NM_PATH, NM_IFACE, "GetAllDevices") {
            let ty = self
                .get_prop(&path, NM_DEVICE_IFACE, "DeviceType")
                .and_then(|v| v.0.as_u64())
                .unwrap_or(0) as u32;
            if ty == dev_type {
                return Some(path);
            }
        }
        None
    }
    fn device_state(&self, path: &str) -> u32 {
        self.get_prop(path, NM_DEVICE_IFACE, "State")
            .and_then(|v| v.0.as_u64())
            .unwrap_or(0) as u32
    }
    fn access_points(&self, wifi_dev: &str) -> Vec<(String, ApInfo)> {
        let mut out = Vec::new();
        for path in self.object_paths(wifi_dev, NM_WIRELESS_IFACE, "GetAllAccessPoints") {
            let Some(ssid_v) = self.get_prop(&path, NM_AP_IFACE, "Ssid") else {
                continue;
            };
            let ssid = match variant_to_setting(&*ssid_v.0) {
                NmSettingValue::Bytes(b) => decode_ssid(&b),
                NmSettingValue::String(s) => s,
                _ => String::new(),
            };
            if ssid.is_empty() {
                continue;
            }
            let strength = self
                .get_prop(&path, NM_AP_IFACE, "Strength")
                .and_then(|v| v.0.as_u64())
                .unwrap_or(0) as i32;
            let flags = self
                .get_prop(&path, NM_AP_IFACE, "Flags")
                .and_then(|v| v.0.as_u64())
                .unwrap_or(0) as u32;
            let wpa = self
                .get_prop(&path, NM_AP_IFACE, "WpaFlags")
                .and_then(|v| v.0.as_u64())
                .unwrap_or(0) as u32;
            let rsn = self
                .get_prop(&path, NM_AP_IFACE, "RsnFlags")
                .and_then(|v| v.0.as_u64())
                .unwrap_or(0) as u32;
            let bssid = self
                .get_prop(&path, NM_AP_IFACE, "HwAddress")
                .and_then(|v| v.0.as_str().map(str::to_owned))
                .unwrap_or_default();
            let frequency = self
                .get_prop(&path, NM_AP_IFACE, "Frequency")
                .and_then(|v| v.0.as_u64())
                .unwrap_or(0) as i32;
            out.push((
                path,
                ApInfo {
                    ssid,
                    strength,
                    security: ap_security(flags, wpa, rsn).to_owned(),
                    bssid,
                    frequency,
                    ..ApInfo::default()
                },
            ));
        }
        out
    }
    fn active_access_point(&self, wifi_dev: &str) -> String {
        self.get_prop(wifi_dev, NM_WIRELESS_IFACE, "ActiveAccessPoint")
            .and_then(|v| v.0.as_str().map(str::to_owned))
            .unwrap_or_else(|| "/".into())
    }
    fn saved_connections(&self) -> Vec<SavedConn> {
        let mut out = Vec::new();
        for path in self.object_paths(NM_SETTINGS_PATH, NM_SETTINGS_IFACE, "ListConnections") {
            let Ok(settings) = self.get_settings(&path) else {
                continue;
            };
            let mut c = SavedConn {
                path: path.clone(),
                autoconnect: true,
                ..SavedConn::default()
            };
            if let Some(conn) = settings.get("connection") {
                c.typ = conn
                    .get("type")
                    .and_then(NmSettingValue::as_str)
                    .unwrap_or("")
                    .to_owned();
                c.id = conn
                    .get("id")
                    .and_then(NmSettingValue::as_str)
                    .unwrap_or("")
                    .to_owned();
                c.uuid = conn
                    .get("uuid")
                    .and_then(NmSettingValue::as_str)
                    .unwrap_or("")
                    .to_owned();
                if let Some(v) = conn.get("autoconnect").and_then(NmSettingValue::as_bool) {
                    c.autoconnect = v;
                }
            }
            if let Some(w) = settings.get("802-11-wireless") {
                if let Some(b) = w.get("ssid").and_then(NmSettingValue::as_bytes) {
                    c.ssid = decode_ssid(b);
                }
            }
            out.push(c);
        }
        out
    }
    fn active_connections(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        let Some(v) = self.get_prop(NM_PATH, NM_IFACE, "ActiveConnections") else {
            return map;
        };
        let Some(it) = v.0.as_iter() else {
            return map;
        };
        for item in it {
            let Some(path) = item.as_str() else {
                continue;
            };
            if let Some(uuid) = self
                .get_prop(path, NM_ACTIVE_IFACE, "Uuid")
                .and_then(|u| u.0.as_str().map(str::to_owned))
            {
                map.insert(uuid, path.to_owned());
            }
        }
        map
    }
    fn global_dns_servers(&self) -> Vec<String> {
        let Some(v) = self.get_prop(NM_PATH, NM_IFACE, "GlobalDnsConfiguration") else {
            return Vec::new();
        };
        dns_servers_from_global_config(&*v.0)
    }
    fn request_scan(&self, wifi_dev: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(NM_BUS_NAME, wifi_dev, Duration::from_secs(5));
        let empty: HashMap<String, dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>> = HashMap::new();
        proxy
            .method_call::<(), _, _, _>(NM_WIRELESS_IFACE, "RequestScan", (empty,))
            .map_err(|e| e.to_string())
    }
    fn disconnect_wifi(&self, wifi_dev: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(NM_BUS_NAME, wifi_dev, Duration::from_secs(5));
        proxy
            .method_call::<(), _, _, _>(NM_DEVICE_IFACE, "Disconnect", ())
            .map_err(|e| e.to_string())
    }
    fn activate_connection(
        &self,
        conn_path: &str,
        device: &str,
        specific: &str,
    ) -> Result<String, String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(NM_BUS_NAME, NM_PATH, Duration::from_secs(30));
        let (active,): (dbus::Path<'static>,) = proxy
            .method_call(
                NM_IFACE,
                "ActivateConnection",
                (
                    dbus::Path::new(conn_path).map_err(|e| e.to_string())?,
                    dbus::Path::new(device).map_err(|e| e.to_string())?,
                    dbus::Path::new(specific).map_err(|e| e.to_string())?,
                ),
            )
            .map_err(|e| e.to_string())?;
        Ok(active.to_string())
    }
    fn add_and_activate(
        &self,
        settings: &NmSettings,
        device: &str,
        specific: &str,
    ) -> Result<(String, String), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(NM_BUS_NAME, NM_PATH, Duration::from_secs(30));
        let (new_conn, active): (dbus::Path<'static>, dbus::Path<'static>) = proxy
            .method_call(
                NM_IFACE,
                "AddAndActivateConnection",
                (
                    nm_to_dbus(settings),
                    dbus::Path::new(device).map_err(|e| e.to_string())?,
                    dbus::Path::new(specific).map_err(|e| e.to_string())?,
                ),
            )
            .map_err(|e| e.to_string())?;
        Ok((new_conn.to_string(), active.to_string()))
    }
    fn wait_for_activation(&self, active: &str) -> Result<(), String> {
        if active.is_empty() || active == "/" {
            return Ok(());
        }
        wait_for_activation_loop(
            || {
                self.get_prop(active, NM_ACTIVE_IFACE, "State")
                    .and_then(|v| v.0.as_u64())
                    .unwrap_or(0) as u32
            },
            Duration::from_secs(30),
            Duration::from_millis(250),
        )
    }
    fn get_settings(&self, conn_path: &str) -> Result<NmSettings, String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(NM_BUS_NAME, conn_path, Duration::from_secs(5));
        let (raw,): (HashMap<String, HashMap<String, dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>>>,) =
            proxy
                .method_call(NM_SETT_CONN_IFACE, "GetSettings", ())
                .map_err(|e| e.to_string())?;
        Ok(DbusNetwork::settings_to_nm(raw))
    }
    fn update_settings(&self, conn_path: &str, settings: &NmSettings) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(NM_BUS_NAME, conn_path, Duration::from_secs(5));
        proxy
            .method_call::<(), _, _, _>(NM_SETT_CONN_IFACE, "Update", (nm_to_dbus(settings),))
            .map_err(|e| e.to_string())
    }
    fn delete_connection(&self, conn_path: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(NM_BUS_NAME, conn_path, Duration::from_secs(5));
        proxy
            .method_call::<(), _, _, _>(NM_SETT_CONN_IFACE, "Delete", ())
            .map_err(|e| e.to_string())
    }
    fn connection_by_uuid(&self, uuid: &str) -> Result<String, String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(NM_BUS_NAME, NM_SETTINGS_PATH, Duration::from_secs(5));
        let (path,): (dbus::Path<'static>,) = proxy
            .method_call(NM_SETTINGS_IFACE, "GetConnectionByUuid", (uuid,))
            .map_err(|e| e.to_string())?;
        Ok(path.to_string())
    }
    fn deactivate_connection(&self, active: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "connection lock poisoned")?;
        let proxy = conn.with_proxy(NM_BUS_NAME, NM_PATH, Duration::from_secs(5));
        proxy
            .method_call::<(), _, _, _>(
                NM_IFACE,
                "DeactivateConnection",
                (dbus::Path::new(active).map_err(|e| e.to_string())?,),
            )
            .map_err(|e| e.to_string())
    }
    fn set_dns(&self, provider: &str, servers: &[String]) -> Result<(), String> {
        run_dns_helper(provider, servers, None, None)
    }
    fn wg_import(&self, path: &str) -> Result<(), String> {
        wg_import(path)
    }
}

/// Published network state plus control methods.
pub struct NetworkState {
    backend: Arc<dyn NetworkBackend>,
    publisher: Option<PublishFn>,
}

impl NetworkState {
    pub fn new(backend: Arc<dyn NetworkBackend>, publisher: Option<PublishFn>) -> Self {
        Self { backend, publisher }
    }

    pub fn publish(&self) {
        if let Ok(bytes) = serde_json::to_vec(&self.snapshot()) {
            publish_frame(&self.publisher, bytes);
        }
    }

    pub fn snapshot(&self) -> Value {
        let saved = self.backend.saved_connections();
        let active = self.backend.active_connections();
        let wifi_dev = self.backend.device_of_type(NM_DEVICE_WIFI);
        let mut wifi = json!({
            "present": wifi_dev.is_some(),
            "enabled": self.backend.wireless_enabled(),
            "connectivity": "Disconnected",
            "ssid": "",
            "strength": 0,
        });
        let mut aps = Vec::new();
        if let Some(dev) = wifi_dev.as_deref() {
            wifi["connectivity"] = json!(connectivity_from_state(self.backend.device_state(dev)));
            let active_ap = self.backend.active_access_point(dev);
            for (path, mut info) in self.backend.access_points(dev) {
                if info.ssid.is_empty() {
                    continue;
                }
                info.active = path == active_ap && active_ap != "/" && !active_ap.is_empty();
                info.saved = ssid_saved(&info.ssid, &saved);
                info.autoconnect = ssid_autoconnect(&info.ssid, &saved);
                if info.active {
                    wifi["ssid"] = json!(info.ssid);
                    wifi["strength"] = json!(info.strength);
                }
                aps.push(ap_frame(&info));
            }
        }

        let wired_dev = self.backend.device_of_type(NM_DEVICE_ETHERNET);
        let mut wired = json!({
            "present": wired_dev.is_some(),
            "connectivity": "Disconnected",
        });
        if let Some(dev) = wired_dev.as_deref() {
            wired["connectivity"] = json!(connectivity_from_state(self.backend.device_state(dev)));
        }

        json!({
            "wifi": wifi,
            "wired": wired,
            "accessPoints": aps,
            "wireguard": wireguard_tunnels(&saved, &active),
            "dns": dns_frame(&self.backend.global_dns_servers()),
        })
    }

    pub fn set_wireless_enabled(&self, enabled: bool) -> Result<(), String> {
        self.backend.set_wireless_enabled(enabled)
    }

    pub fn wifi_scan(&self) -> Result<(), String> {
        let wifi_dev = self
            .backend
            .device_of_type(NM_DEVICE_WIFI)
            .ok_or_else(|| "no wifi device".to_string())?;
        self.backend.request_scan(&wifi_dev)
    }

    pub fn wifi_connect(
        &self,
        ssid: &str,
        password: &str,
        bssid: &str,
        hidden: bool,
    ) -> Result<(), String> {
        if ssid.is_empty() {
            return Err("empty ssid".into());
        }
        let wifi_dev = self
            .backend
            .device_of_type(NM_DEVICE_WIFI)
            .ok_or_else(|| "no wifi device".to_string())?;
        let (specific, ap) = self.best_ap_for_ssid(&wifi_dev, ssid, bssid);
        let ap_sec = ap.as_ref().map(|a| a.security.clone()).unwrap_or_default();
        let nm_band = ap
            .as_ref()
            .map(|a| nm_band_for_frequency(a.frequency).to_string())
            .unwrap_or_default();

        for c in self.backend.saved_connections() {
            if c.typ == "802-11-wireless" && c.ssid == ssid {
                if !password.is_empty() {
                    self.update_password(&c.path, password, key_mgmt_for_security(&ap_sec))?;
                }
                if !bssid.is_empty() && !nm_band.is_empty() {
                    self.update_band(&c.path, &nm_band)?;
                }
                let active =
                    self.backend
                        .activate_connection(&c.path, &wifi_dev, &specific)?;
                return self.backend.wait_for_activation(&active);
            }
        }
        let settings = wifi_connect_settings(ssid, password, bssid, ap.as_ref(), hidden);
        let (_new_conn, new_active) =
            self.backend
                .add_and_activate(&settings, &wifi_dev, &specific)?;
        self.backend.wait_for_activation(&new_active)
    }

    fn editable_settings(&self, conn: &str) -> Result<NmSettings, String> {
        let mut s = self.backend.get_settings(conn)?;
        drop_legacy_addresses(&mut s);
        Ok(s)
    }

    fn update_password(&self, conn: &str, password: &str, key_mgmt: &str) -> Result<(), String> {
        let mut s = self.editable_settings(conn)?;
        let sec = s
            .entry("802-11-wireless-security".into())
            .or_insert_with(HashMap::new);
        if !sec.contains_key("key-mgmt") {
            sec.insert("key-mgmt".into(), NmSettingValue::String(key_mgmt.to_owned()));
        }
        sec.insert("psk".into(), NmSettingValue::String(password.to_owned()));
        self.backend.update_settings(conn, &s)
    }

    fn update_band(&self, conn: &str, band: &str) -> Result<(), String> {
        let mut s = self.editable_settings(conn)?;
        let w = s
            .entry("802-11-wireless".into())
            .or_insert_with(HashMap::new);
        w.insert("band".into(), NmSettingValue::String(band.to_owned()));
        self.backend.update_settings(conn, &s)
    }

    fn update_autoconnect(&self, conn: &str, enabled: bool) -> Result<(), String> {
        let mut s = self.editable_settings(conn)?;
        let c = s.entry("connection".into()).or_insert_with(HashMap::new);
        c.insert("autoconnect".into(), NmSettingValue::Bool(enabled));
        self.backend.update_settings(conn, &s)
    }

    pub fn best_ap_for_ssid(
        &self,
        wifi_dev: &str,
        ssid: &str,
        bssid: &str,
    ) -> (String, Option<ApInfo>) {
        let mut best_path = "/".to_string();
        let mut best: Option<ApInfo> = None;
        for (path, info) in self.backend.access_points(wifi_dev) {
            if info.ssid != ssid {
                continue;
            }
            if !bssid.is_empty() {
                if info.bssid.eq_ignore_ascii_case(bssid) {
                    return (path, Some(info));
                }
                continue;
            }
            if best.as_ref().map(|b| info.strength > b.strength).unwrap_or(true) {
                best_path = path;
                best = Some(info);
            }
        }
        (best_path, best)
    }

    pub fn wifi_disconnect(&self) -> Result<(), String> {
        let wifi_dev = self
            .backend
            .device_of_type(NM_DEVICE_WIFI)
            .ok_or_else(|| "no wifi device".to_string())?;
        self.backend.disconnect_wifi(&wifi_dev)
    }

    pub fn wifi_forget(&self, ssid: &str) -> Result<(), String> {
        if ssid.is_empty() {
            return Err("empty ssid".into());
        }
        for c in self.backend.saved_connections() {
            if c.typ == "802-11-wireless" && c.ssid == ssid {
                return self.backend.delete_connection(&c.path);
            }
        }
        Err(format!("no saved network: {ssid}"))
    }

    pub fn wifi_set_autoconnect(&self, ssid: &str, enabled: bool) -> Result<(), String> {
        if ssid.is_empty() {
            return Err("empty ssid".into());
        }
        for c in self.backend.saved_connections() {
            if c.typ == "802-11-wireless" && c.ssid == ssid {
                return self.update_autoconnect(&c.path, enabled);
            }
        }
        Err(format!("no saved network: {ssid}"))
    }

    pub fn set_dns(&self, provider: &str, servers: &[String]) -> Result<(), String> {
        self.backend.set_dns(provider, servers)?;
        self.publish();
        Ok(())
    }

    pub fn wg_set_active(&self, uuid: &str, active: bool) -> Result<(), String> {
        if uuid.is_empty() {
            return Err("empty uuid".into());
        }
        if active {
            let conn = self.backend.connection_by_uuid(uuid)?;
            let _ = self.backend.activate_connection(&conn, "/", "/")?;
            return Ok(());
        }
        if let Some(ac) = self.backend.active_connections().get(uuid) {
            return self.backend.deactivate_connection(ac);
        }
        Err(format!("tunnel not active: {uuid}"))
    }

    pub fn wg_delete(&self, uuid: &str) -> Result<(), String> {
        if uuid.is_empty() {
            return Err("empty uuid".into());
        }
        let conn = self.backend.connection_by_uuid(uuid)?;
        self.backend.delete_connection(&conn)
    }

    pub fn wg_import(&self, path: &str) -> Result<(), String> {
        self.backend.wg_import(path)
    }
}

/// Control-call names the daemon registers for this module.
pub fn network_call_names() -> &'static [&'static str] {
    &[
        "network.wifiSetEnabled",
        "network.wifiScan",
        "network.wifiConnect",
        "network.wifiDisconnect",
        "network.wifiForget",
        "network.wifiSetAutoconnect",
        "network.dnsSet",
        "network.wgActivate",
        "network.wgDeactivate",
        "network.wgImport",
        "network.wgDelete",
    ]
}

pub fn decode_ssid(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

pub fn band_for_frequency(mhz: i32) -> &'static str {
    match mhz {
        m if m <= 0 => "",
        m if m < 2500 => "2.4",
        m if m < 5925 => "5",
        _ => "6",
    }
}

pub fn nm_band_for_frequency(mhz: i32) -> &'static str {
    match band_for_frequency(mhz) {
        "2.4" => "bg",
        "5" => "a",
        _ => "",
    }
}

pub fn ap_frame(a: &ApInfo) -> Value {
    json!({
        "ssid": a.ssid,
        "strength": a.strength,
        "security": a.security,
        "bssid": a.bssid,
        "frequency": a.frequency,
        "band": band_for_frequency(a.frequency),
        "saved": a.saved,
        "active": a.active,
        "autoconnect": a.autoconnect,
    })
}

pub fn ssid_saved(ssid: &str, saved: &[SavedConn]) -> bool {
    saved
        .iter()
        .any(|c| c.typ == "802-11-wireless" && c.ssid == ssid)
}

pub fn ssid_autoconnect(ssid: &str, saved: &[SavedConn]) -> bool {
    for c in saved {
        if c.typ == "802-11-wireless" && c.ssid == ssid {
            return c.autoconnect;
        }
    }
    false
}

pub fn connectivity_from_state(state: u32) -> &'static str {
    match state {
        100 => "Connected",
        40..=99 => "Connecting",
        _ => "Disconnected",
    }
}

pub fn ap_security(flags: u32, wpa: u32, rsn: u32) -> &'static str {
    const PRIVACY: u32 = 0x1;
    const KM_8021X: u32 = 0x200;
    const KM_SAE: u32 = 0x400;
    if rsn & KM_SAE != 0 || wpa & KM_SAE != 0 {
        "Wpa3"
    } else if rsn & KM_8021X != 0 || wpa & KM_8021X != 0 {
        "Enterprise"
    } else if rsn != 0 {
        "Wpa2"
    } else if wpa != 0 {
        "Wpa"
    } else if flags & PRIVACY != 0 {
        "Wep"
    } else {
        "None"
    }
}

pub fn key_mgmt_for_security(security: &str) -> &'static str {
    if security == "Wpa3" {
        "sae"
    } else {
        "wpa-psk"
    }
}

pub fn wifi_connect_settings(
    ssid: &str,
    password: &str,
    bssid: &str,
    ap: Option<&ApInfo>,
    hidden: bool,
) -> NmSettings {
    let mut wireless = HashMap::new();
    wireless.insert(
        "ssid".into(),
        NmSettingValue::Bytes(ssid.as_bytes().to_vec()),
    );
    wireless.insert(
        "mode".into(),
        NmSettingValue::String("infrastructure".into()),
    );
    if hidden {
        wireless.insert("hidden".into(), NmSettingValue::Bool(true));
    }
    if !bssid.is_empty() {
        if let Some(ap) = ap {
            let band = nm_band_for_frequency(ap.frequency);
            if !band.is_empty() {
                wireless.insert("band".into(), NmSettingValue::String(band.into()));
            }
        }
    }
    let mut connection = HashMap::new();
    connection.insert("id".into(), NmSettingValue::String(ssid.to_owned()));
    connection.insert(
        "type".into(),
        NmSettingValue::String("802-11-wireless".into()),
    );
    let mut settings = HashMap::new();
    settings.insert("connection".into(), connection);
    settings.insert("802-11-wireless".into(), wireless);
    if !password.is_empty() {
        let key_mgmt = ap
            .map(|a| key_mgmt_for_security(&a.security))
            .unwrap_or("wpa-psk");
        let mut sec = HashMap::new();
        sec.insert(
            "key-mgmt".into(),
            NmSettingValue::String(key_mgmt.to_owned()),
        );
        sec.insert("psk".into(), NmSettingValue::String(password.to_owned()));
        settings.insert("802-11-wireless-security".into(), sec);
    }
    settings
}

pub fn drop_legacy_addresses(s: &mut NmSettings) {
    for group in ["ipv4", "ipv6"] {
        if let Some(keys) = s.get_mut(group) {
            keys.remove("addresses");
            keys.remove("routes");
        }
    }
}

pub fn wireguard_tunnels(saved: &[SavedConn], active: &HashMap<String, String>) -> Vec<Value> {
    saved
        .iter()
        .filter(|c| c.typ == "wireguard")
        .map(|c| {
            json!({
                "uuid": c.uuid,
                "name": c.id,
                "active": active.contains_key(&c.uuid),
            })
        })
        .collect()
}

pub fn dns_frame(servers: &[String]) -> Value {
    json!({
        "provider": dns_provider_for_servers(servers),
        "servers": servers,
    })
}

pub fn dns_servers_for_selection(
    provider: &str,
    custom: &[String],
) -> Result<Option<Vec<String>>, String> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "dhcp" => Ok(None),
        "cloudflare" => Ok(Some(
            CLOUDFLARE_DNS_SERVERS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        )),
        "google" => Ok(Some(
            GOOGLE_DNS_SERVERS.iter().map(|s| (*s).to_string()).collect(),
        )),
        "custom" => {
            let mut servers = Vec::new();
            let mut seen = HashSet::new();
            for raw in custom {
                let parsed: IpAddr = raw
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid DNS server {raw:?}"))?;
                let canonical = parsed.to_canonical();
                if seen.insert(canonical) {
                    servers.push(canonical.to_string());
                }
            }
            if servers.is_empty() {
                return Err("enter at least one DNS server".into());
            }
            Ok(Some(servers))
        }
        other => Err(format!("unknown DNS provider {other:?}")),
    }
}

pub fn dns_helper_args(provider: &str, custom: &[String]) -> Result<Vec<String>, String> {
    let normalized = provider.trim().to_ascii_lowercase();
    let servers = dns_servers_for_selection(&normalized, custom)?;
    let mut args = vec![normalized];
    if let Some(list) = servers {
        args.extend(list);
    }
    Ok(args)
}

pub fn dns_provider_for_servers(servers: &[String]) -> &'static str {
    if servers.is_empty() {
        "dhcp"
    } else if same_dns_servers(servers, CLOUDFLARE_DNS_SERVERS) {
        "cloudflare"
    } else if same_dns_servers(servers, GOOGLE_DNS_SERVERS) {
        "google"
    } else {
        "custom"
    }
}

fn same_dns_servers(got: &[String], want: &[&str]) -> bool {
    if got.len() != want.len() {
        return false;
    }
    want.iter().all(|expected| got.iter().any(|actual| actual == expected))
}

pub fn dns_helper_path(packaged: &Path, shell_dir: Option<&str>) -> String {
    if packaged.exists() {
        return packaged.to_string_lossy().into_owned();
    }
    if let Some(dir) = shell_dir.filter(|s| !s.is_empty()) {
        return Path::new(dir)
            .join("..")
            .join("system")
            .join("helpers")
            .join("network")
            .join("toren-dns")
            .to_string_lossy()
            .into_owned();
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("toren-dns").to_string_lossy().into_owned();
        }
    }
    "toren-dns".into()
}

pub fn run_dns_helper(
    provider: &str,
    custom: &[String],
    packaged: Option<&Path>,
    shell_dir: Option<&str>,
) -> Result<(), String> {
    let args = dns_helper_args(provider, custom)?;
    let helper = dns_helper_path(
        packaged.unwrap_or_else(|| Path::new("/usr/bin/toren-dns")),
        shell_dir,
    );
    let out = Command::new(&helper)
        .args(&args)
        .output()
        .map_err(|e| format!("DNS change failed: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let mut message = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if message.is_empty() {
        message = String::from_utf8_lossy(&out.stderr).trim().to_string();
    }
    if message.is_empty() {
        message = format!("helper exited {}", out.status);
    }
    Err(format!("DNS change failed: {message}"))
}

pub fn wg_import(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("empty path".into());
    }
    let out = Command::new("nmcli")
        .args(["connection", "import", "type", "wireguard", "file", path])
        .output()
        .map_err(|e| format!("wireguard import failed: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "wireguard import failed: {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stdout)
        ))
    }
}

/// Coalesce a burst of NetworkManager signals: returns true when a publish
/// should fire after the settle window.
pub fn should_publish_after_settle(pending: bool, elapsed: Duration, settle: Duration) -> bool {
    pending && elapsed >= settle
}

pub const NETWORK_SETTLE: Duration = Duration::from_millis(150);

/// Wait until an active connection reaches activated (2) or deactivated (4).
pub fn activation_outcome(state: u32) -> Option<Result<(), String>> {
    match state {
        2 => Some(Ok(())),
        4 => Some(Err("could not connect (check the password)".into())),
        _ => None,
    }
}

pub fn wait_for_activation_loop<F>(mut state: F, timeout: Duration, step: Duration) -> Result<(), String>
where
    F: FnMut() -> u32,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(result) = activation_outcome(state()) {
            return result;
        }
        std::thread::sleep(step);
    }
    Err("connection timed out".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Mutex;

    struct FakeNm {
        wifi: Mutex<bool>,
        saved: Mutex<Vec<SavedConn>>,
        aps: Mutex<Vec<(String, ApInfo)>>,
        dns: Mutex<Vec<String>>,
        deleted: Mutex<Vec<String>>,
    }

    impl FakeNm {
        fn new() -> Self {
            Self {
                wifi: Mutex::new(true),
                saved: Mutex::new(Vec::new()),
                aps: Mutex::new(Vec::new()),
                dns: Mutex::new(Vec::new()),
                deleted: Mutex::new(Vec::new()),
            }
        }
    }

    impl NetworkBackend for FakeNm {
        fn wireless_enabled(&self) -> bool {
            *self.wifi.lock().unwrap()
        }
        fn set_wireless_enabled(&self, enabled: bool) -> Result<(), String> {
            *self.wifi.lock().unwrap() = enabled;
            Ok(())
        }
        fn device_of_type(&self, dev_type: u32) -> Option<String> {
            if dev_type == NM_DEVICE_WIFI {
                Some("/wifi".into())
            } else {
                None
            }
        }
        fn device_state(&self, _path: &str) -> u32 {
            100
        }
        fn access_points(&self, _wifi_dev: &str) -> Vec<(String, ApInfo)> {
            self.aps.lock().unwrap().clone()
        }
        fn active_access_point(&self, _wifi_dev: &str) -> String {
            self.aps
                .lock()
                .unwrap()
                .first()
                .map(|(p, _)| p.clone())
                .unwrap_or_else(|| "/".into())
        }
        fn saved_connections(&self) -> Vec<SavedConn> {
            self.saved.lock().unwrap().clone()
        }
        fn active_connections(&self) -> HashMap<String, String> {
            HashMap::new()
        }
        fn global_dns_servers(&self) -> Vec<String> {
            self.dns.lock().unwrap().clone()
        }
        fn request_scan(&self, _wifi_dev: &str) -> Result<(), String> {
            Ok(())
        }
        fn disconnect_wifi(&self, _wifi_dev: &str) -> Result<(), String> {
            Ok(())
        }
        fn activate_connection(
            &self,
            _conn: &str,
            _device: &str,
            _specific: &str,
        ) -> Result<String, String> {
            Ok("/active".into())
        }
        fn add_and_activate(
            &self,
            _settings: &NmSettings,
            _device: &str,
            _specific: &str,
        ) -> Result<(String, String), String> {
            Ok(("/new".into(), "/active".into()))
        }
        fn wait_for_activation(&self, _active: &str) -> Result<(), String> {
            Ok(())
        }
        fn get_settings(&self, _conn: &str) -> Result<NmSettings, String> {
            Ok(HashMap::new())
        }
        fn update_settings(&self, _conn: &str, _settings: &NmSettings) -> Result<(), String> {
            Ok(())
        }
        fn delete_connection(&self, conn: &str) -> Result<(), String> {
            self.deleted.lock().unwrap().push(conn.to_owned());
            Ok(())
        }
        fn connection_by_uuid(&self, uuid: &str) -> Result<String, String> {
            Ok(format!("/conn/{uuid}"))
        }
        fn deactivate_connection(&self, _active: &str) -> Result<(), String> {
            Ok(())
        }
        fn set_dns(&self, _provider: &str, servers: &[String]) -> Result<(), String> {
            *self.dns.lock().unwrap() = servers.to_vec();
            Ok(())
        }
        fn wg_import(&self, path: &str) -> Result<(), String> {
            if path.is_empty() {
                Err("empty path".into())
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn ap_security_ladder() {
        const PRIVACY: u32 = 0x1;
        const PSK: u32 = 0x100;
        const KM_8021X: u32 = 0x200;
        const SAE: u32 = 0x400;
        let cases = [
            ("open", 0, 0, 0, "None"),
            ("wep", PRIVACY, 0, 0, "Wep"),
            ("wpa only", PRIVACY, PSK, 0, "Wpa"),
            ("wpa2 rsn", PRIVACY, 0, PSK, "Wpa2"),
            ("wpa2 measured", 0x1, 392, 392, "Wpa2"),
            ("wpa3 sae in rsn", PRIVACY, 0, SAE, "Wpa3"),
            ("wpa3 sae in wpa", PRIVACY, SAE, 0, "Wpa3"),
            ("enterprise rsn", PRIVACY, 0, KM_8021X, "Enterprise"),
            ("enterprise beats wpa2", PRIVACY, 0, KM_8021X | PSK, "Enterprise"),
        ];
        for (name, flags, wpa, rsn, want) in cases {
            assert_eq!(
                ap_security(flags, wpa, rsn),
                want,
                "{name}: ap_security({flags:#x},{wpa:#x},{rsn:#x})"
            );
        }
    }

    #[test]
    fn connectivity_from_state_maps_nm_device_state() {
        let cases = [
            (100, "Connected"),
            (40, "Connecting"),
            (60, "Connecting"),
            (90, "Connecting"),
            (30, "Disconnected"),
            (20, "Disconnected"),
            (0, "Disconnected"),
            (120, "Disconnected"),
        ];
        for (state, want) in cases {
            assert_eq!(connectivity_from_state(state), want);
        }
    }

    #[test]
    fn wifi_connect_settings_shape() {
        let wpa2 = ApInfo {
            security: "Wpa2".into(),
            frequency: 5240,
            ..ApInfo::default()
        };
        let wpa3 = ApInfo {
            security: "Wpa3".into(),
            frequency: 5240,
            ..ApInfo::default()
        };
        struct Case<'a> {
            name: &'a str,
            ssid: &'a str,
            password: &'a str,
            bssid: &'a str,
            ap: Option<&'a ApInfo>,
            hidden: bool,
            want_security: bool,
            want_key_mgmt: &'a str,
            want_band_key: bool,
            want_band: &'a str,
        }
        let cases = [
            Case {
                name: "open network",
                ssid: "cafe",
                password: "",
                bssid: "",
                ap: None,
                hidden: false,
                want_security: false,
                want_key_mgmt: "",
                want_band_key: false,
                want_band: "",
            },
            Case {
                name: "wpa2 with bssid pins band a",
                ssid: "home",
                password: "hunter2",
                bssid: "AA:BB:CC:DD:EE:FF",
                ap: Some(&wpa2),
                hidden: false,
                want_security: true,
                want_key_mgmt: "wpa-psk",
                want_band_key: true,
                want_band: "a",
            },
            Case {
                name: "wpa3 uses sae",
                ssid: "secure",
                password: "hunter2",
                bssid: "AA:BB:CC:DD:EE:FF",
                ap: Some(&wpa3),
                hidden: false,
                want_security: true,
                want_key_mgmt: "sae",
                want_band_key: true,
                want_band: "a",
            },
            Case {
                name: "nil ap omits band",
                ssid: "roam",
                password: "hunter2",
                bssid: "AA:BB:CC:DD:EE:FF",
                ap: None,
                hidden: false,
                want_security: true,
                want_key_mgmt: "wpa-psk",
                want_band_key: false,
                want_band: "",
            },
            Case {
                name: "empty bssid omits band",
                ssid: "roam",
                password: "hunter2",
                bssid: "",
                ap: Some(&wpa2),
                hidden: false,
                want_security: true,
                want_key_mgmt: "wpa-psk",
                want_band_key: false,
                want_band: "",
            },
            Case {
                name: "hidden open network",
                ssid: "secret",
                password: "",
                bssid: "",
                ap: None,
                hidden: true,
                want_security: false,
                want_key_mgmt: "",
                want_band_key: false,
                want_band: "",
            },
            Case {
                name: "hidden wpa2 keeps security",
                ssid: "secret",
                password: "hunter2",
                bssid: "",
                ap: None,
                hidden: true,
                want_security: true,
                want_key_mgmt: "wpa-psk",
                want_band_key: false,
                want_band: "",
            },
        ];
        for c in cases {
            let s = wifi_connect_settings(c.ssid, c.password, c.bssid, c.ap, c.hidden);
            let ssid = s["802-11-wireless"]["ssid"].as_bytes().unwrap();
            assert_eq!(std::str::from_utf8(ssid).unwrap(), c.ssid, "{}", c.name);
            assert_eq!(
                s["connection"]["type"].as_str().unwrap(),
                "802-11-wireless",
                "{}",
                c.name
            );
            let has_band = s["802-11-wireless"].contains_key("band");
            assert_eq!(has_band, c.want_band_key, "{}", c.name);
            if c.want_band_key {
                assert_eq!(
                    s["802-11-wireless"]["band"].as_str().unwrap(),
                    c.want_band,
                    "{}",
                    c.name
                );
            }
            let has_sec = s.contains_key("802-11-wireless-security");
            assert_eq!(has_sec, c.want_security, "{}", c.name);
            if c.want_security {
                assert_eq!(
                    s["802-11-wireless-security"]["key-mgmt"].as_str().unwrap(),
                    c.want_key_mgmt,
                    "{}",
                    c.name
                );
                assert_eq!(
                    s["802-11-wireless-security"]["psk"].as_str().unwrap(),
                    c.password,
                    "{}",
                    c.name
                );
            }
            let has_hid = s["802-11-wireless"].contains_key("hidden");
            assert_eq!(has_hid, c.hidden, "{}", c.name);
            if c.hidden {
                assert_eq!(s["802-11-wireless"]["hidden"].as_bool(), Some(true));
            }
        }
    }

    #[test]
    fn band_for_frequency_labels() {
        let cases = [
            (0, ""),
            (2412, "2.4"),
            (2484, "2.4"),
            (2499, "2.4"),
            (2500, "5"),
            (5240, "5"),
            (5924, "5"),
            (5925, "6"),
            (5955, "6"),
            (7115, "6"),
        ];
        for (mhz, want) in cases {
            assert_eq!(band_for_frequency(mhz), want);
        }
    }

    #[test]
    fn nm_band_for_frequency_maps() {
        let cases = [
            (0, ""),
            (2412, "bg"),
            (5240, "a"),
            (5924, "a"),
            (5955, ""),
            (7115, ""),
        ];
        for (mhz, want) in cases {
            assert_eq!(nm_band_for_frequency(mhz), want);
        }
    }

    #[test]
    fn key_mgmt_for_security_selects_sae_only_for_wpa3() {
        for (security, want) in [
            ("Wpa3", "sae"),
            ("Wpa2", "wpa-psk"),
            ("Wpa", "wpa-psk"),
            ("None", "wpa-psk"),
            ("", "wpa-psk"),
        ] {
            assert_eq!(key_mgmt_for_security(security), want);
        }
    }

    #[test]
    fn ssid_saved_matches_wifi_profiles_only() {
        let saved = vec![
            SavedConn {
                typ: "802-11-wireless".into(),
                ssid: "home".into(),
                ..SavedConn::default()
            },
            SavedConn {
                typ: "wireguard".into(),
                id: "vpn".into(),
                ..SavedConn::default()
            },
            SavedConn {
                typ: "802-3-ethernet".into(),
                ssid: "cafe".into(),
                ..SavedConn::default()
            },
        ];
        assert!(ssid_saved("home", &saved));
        assert!(!ssid_saved("cafe", &saved));
        assert!(!ssid_saved("unknown", &saved));
    }

    #[test]
    fn ssid_autoconnect_reads_saved_wifi() {
        let saved = vec![
            SavedConn {
                typ: "802-11-wireless".into(),
                ssid: "home".into(),
                autoconnect: true,
                ..SavedConn::default()
            },
            SavedConn {
                typ: "802-11-wireless".into(),
                ssid: "cafe".into(),
                autoconnect: false,
                ..SavedConn::default()
            },
            SavedConn {
                typ: "802-3-ethernet".into(),
                ssid: "wired".into(),
                autoconnect: true,
                ..SavedConn::default()
            },
        ];
        assert!(ssid_autoconnect("home", &saved));
        assert!(!ssid_autoconnect("cafe", &saved));
        assert!(!ssid_autoconnect("wired", &saved));
        assert!(!ssid_autoconnect("unknown", &saved));
    }

    #[test]
    fn ap_frame_carries_reveal_fields() {
        let f = ap_frame(&ApInfo {
            ssid: "M".into(),
            strength: 50,
            security: "Wpa2".into(),
            bssid: "D6:31:27:89:88:78".into(),
            frequency: 5280,
            saved: true,
            active: true,
            autoconnect: true,
        });
        for k in [
            "ssid",
            "strength",
            "security",
            "bssid",
            "frequency",
            "saved",
            "active",
            "autoconnect",
        ] {
            assert!(f.get(k).is_some(), "ap_frame missing key {k}");
        }
        assert_eq!(f["ssid"], "M");
        assert_eq!(f["strength"], 50);
        assert_eq!(f["active"], true);
        assert_eq!(f["band"], "5");
    }

    #[test]
    fn drop_legacy_addresses_prunes_mirrors() {
        let mut s: NmSettings = HashMap::new();
        s.insert(
            "connection".into(),
            HashMap::from([("id".into(), NmSettingValue::String("M".into()))]),
        );
        s.insert(
            "ipv4".into(),
            HashMap::from([
                ("method".into(), NmSettingValue::String("manual".into())),
                ("addresses".into(), NmSettingValue::Other),
                ("routes".into(), NmSettingValue::Other),
                ("address-data".into(), NmSettingValue::Other),
            ]),
        );
        s.insert(
            "ipv6".into(),
            HashMap::from([
                ("method".into(), NmSettingValue::String("auto".into())),
                ("addresses".into(), NmSettingValue::Other),
                ("routes".into(), NmSettingValue::Other),
            ]),
        );
        drop_legacy_addresses(&mut s);
        for group in ["ipv4", "ipv6"] {
            for key in ["addresses", "routes"] {
                assert!(
                    !s[group].contains_key(key),
                    "{group}.{key} survived the prune"
                );
            }
        }
        assert!(s["ipv4"].contains_key("address-data"));
        assert_eq!(s["ipv4"]["method"].as_str(), Some("manual"));
        assert_eq!(s["connection"]["id"].as_str(), Some("M"));
    }

    #[test]
    fn dns_servers_for_selection_cases() {
        assert_eq!(dns_servers_for_selection("dhcp", &[]).unwrap(), None);
        assert_eq!(
            dns_servers_for_selection("cloudflare", &[]).unwrap().unwrap(),
            CLOUDFLARE_DNS_SERVERS
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            dns_servers_for_selection("google", &[]).unwrap().unwrap(),
            GOOGLE_DNS_SERVERS
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
        let custom = dns_servers_for_selection(
            "custom",
            &[
                " 192.0.2.53 ".into(),
                "2001:db8::53".into(),
                "192.0.2.53".into(),
            ],
        )
        .unwrap()
        .unwrap();
        assert_eq!(custom, vec!["192.0.2.53", "2001:db8::53"]);
        assert!(dns_servers_for_selection("custom", &[]).is_err());
        assert!(dns_servers_for_selection("custom", &["dns.example.com".into()]).is_err());
        assert!(dns_servers_for_selection("quad9", &[]).is_err());
    }

    #[test]
    fn dns_provider_for_servers_cases() {
        assert_eq!(dns_provider_for_servers(&[]), "dhcp");
        assert_eq!(
            dns_provider_for_servers(&[
                "2606:4700:4700::1001".into(),
                "1.0.0.1".into(),
                "2606:4700:4700::1111".into(),
                "1.1.1.1".into(),
            ]),
            "cloudflare"
        );
        assert_eq!(
            dns_provider_for_servers(&[
                "8.8.8.8".into(),
                "8.8.4.4".into(),
                "2001:4860:4860::8888".into(),
                "2001:4860:4860::8844".into(),
            ]),
            "google"
        );
        assert_eq!(dns_provider_for_servers(&["1.1.1.1".into()]), "custom");
        assert_eq!(dns_provider_for_servers(&["192.0.2.53".into()]), "custom");
    }

    #[test]
    fn dns_helper_args_normalizes_custom() {
        let got = dns_helper_args("Custom", &["192.0.2.53".into(), "2001:db8::53".into()]).unwrap();
        assert_eq!(got, vec!["custom", "192.0.2.53", "2001:db8::53"]);
    }

    #[test]
    fn dns_helper_path_uses_executable_directory() {
        let tmp = tempfile_dir();
        let absent = tmp.join("absent-toren-dns");
        let got = dns_helper_path(&absent, None);
        let exe = env::current_exe().unwrap();
        let want = exe.parent().unwrap().join("toren-dns");
        assert_eq!(got, want.to_string_lossy());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dns_helper_path_prefers_packaged() {
        let tmp = tempfile_dir();
        let pkg = tmp.join("toren-dns");
        fs::write(&pkg, b"#!/bin/sh\n").unwrap();
        let got = dns_helper_path(&pkg, None);
        assert_eq!(got, pkg.to_string_lossy());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn snapshot_and_forget_use_fake_backend() {
        let backend = Arc::new(FakeNm::new());
        backend.aps.lock().unwrap().push((
            "/ap1".into(),
            ApInfo {
                ssid: "home".into(),
                strength: 70,
                security: "Wpa2".into(),
                bssid: "AA:BB:CC:DD:EE:FF".into(),
                frequency: 5240,
                ..ApInfo::default()
            },
        ));
        backend.saved.lock().unwrap().push(SavedConn {
            path: "/saved/home".into(),
            typ: "802-11-wireless".into(),
            ssid: "home".into(),
            autoconnect: true,
            ..SavedConn::default()
        });
        let state = NetworkState::new(backend.clone(), None);
        let snap = state.snapshot();
        assert_eq!(snap["wifi"]["ssid"], "home");
        assert_eq!(snap["accessPoints"][0]["saved"], true);
        state.wifi_forget("home").unwrap();
        assert_eq!(backend.deleted.lock().unwrap().as_slice(), ["/saved/home"]);
        assert_eq!(network_call_names().len(), 11);
    }

    fn tempfile_dir() -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "toren-network-test-{}-{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
                + std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}
