//! 连接地址簿：用户手动维护的 SSH 连接与分组，保存为配置目录下的 `connections.json`。
//!
//! 地址簿是用户级数据，与工作区和窗口无关。文件只记录连接地址和分组，不保存密码：密码由
//! `winc-app` 的凭据存储以连接的稳定标识为键保存。

use std::path::{Path, PathBuf};

use crate::json::Json;

/// 地址簿的文件名：与 `config.json`、`state.json` 放在同一个目录。
pub const CONNECTIONS_FILE: &str = "connections.json";

/// 一个分组。分组可以嵌套，`parent` 是上一级分组的标识，顶层分组为 `None`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionGroup {
    /// 稳定的标识。
    pub id: String,
    /// 显示名。
    pub name: String,
    /// 上一级分组。
    pub parent: Option<String>,
}

/// 一条保存的 SSH 连接。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionRecord {
    /// 稳定的标识，也是系统凭据存储中登录密码的键。
    pub id: String,
    /// 显示名。
    pub name: String,
    /// 主机名或 IP 地址（IPv6 地址不带方括号）。
    pub host: String,
    /// 登录用户。
    pub user: String,
    /// 端口；`None` 用 `ssh` 的默认端口。
    pub port: Option<u16>,
    /// 从 `~/.ssh/config` 导入时的原 `Host` 名；连接时用作 `ssh` 的主机参数，以继续匹配原条目。
    pub alias: Option<String>,
    /// 连接使用的本地私钥文件；留空由系统 OpenSSH 按默认规则选择。
    pub identity_file: Option<String>,
    /// 所在分组。
    pub group: Option<String>,
}

/// 连接地址簿的内容。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Connections {
    /// 全部分组，按显示顺序。
    pub groups: Vec<ConnectionGroup>,
    /// 全部连接，按显示顺序。
    pub connections: Vec<ConnectionRecord>,
}

impl Connections {
    /// 返回地址簿的路径：配置目录下的 `connections.json`。
    pub fn path() -> Option<PathBuf> {
        crate::files::config_dir().map(|dir| dir.join(CONNECTIONS_FILE))
    }

    /// 读取地址簿；文件不存在或无法读取时返回空地址簿。
    pub fn load() -> Self {
        Self::path()
            .and_then(|path| Self::read(&path))
            .unwrap_or_default()
    }

    /// 从 `path` 读取地址簿；文件不存在或无法读取时返回 `None`。
    pub fn read(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        Some(Self::parse(&text))
    }

    /// 把地址簿写到 `path`。
    ///
    /// # Errors
    ///
    /// 目录无法创建或文件写入失败时返回错误。
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        crate::files::write_atomic(path, &self.to_json())
    }

    /// 按容错规则解析 `connections.json`：不是 JSON 对象时返回空地址簿；缺少必填字段、标识重复的
    /// 项被丢弃；上级不存在的分组回到顶层；指向不存在分组的连接成为顶层连接。
    pub fn parse(text: &str) -> Self {
        let parsed = Json::parse(text);
        let Some(root) = parsed.as_ref().and_then(Json::as_object) else {
            return Self::default();
        };
        let mut groups: Vec<ConnectionGroup> = Vec::new();
        for item in array_field(root, "groups") {
            let Some(fields) = item.as_object() else {
                continue;
            };
            let Some(id) = text_field(fields, "id") else {
                continue;
            };
            if groups.iter().any(|group| group.id == id) {
                continue;
            }
            let Some(name) = text_field(fields, "name") else {
                continue;
            };
            let parent = text_field(fields, "parent");
            groups.push(ConnectionGroup { id, name, parent });
        }
        let known: Vec<String> = groups.iter().map(|group| group.id.clone()).collect();
        for group in &mut groups {
            if group
                .parent
                .as_ref()
                .is_some_and(|parent| !known.contains(parent))
            {
                group.parent = None;
            }
        }
        let mut connections: Vec<ConnectionRecord> = Vec::new();
        for item in array_field(root, "connections") {
            let Some(fields) = item.as_object() else {
                continue;
            };
            let Some(id) = text_field(fields, "id") else {
                continue;
            };
            if connections.iter().any(|record| record.id == id) {
                continue;
            }
            let (Some(name), Some(host), Some(user)) = (
                text_field(fields, "name"),
                text_field(fields, "host"),
                text_field(fields, "user"),
            ) else {
                continue;
            };
            let port = port_field(fields);
            let alias = text_field(fields, "alias");
            let identity_file = text_field(fields, "identityFile");
            let group = text_field(fields, "group");
            connections.push(ConnectionRecord {
                id,
                name,
                host,
                user,
                port,
                alias,
                identity_file,
                group,
            });
        }
        let mut loaded = Self {
            groups,
            connections,
        };
        loaded.prune();
        loaded
    }

    /// 序列化为带缩进的 JSON 文本。
    pub fn to_json(&self) -> String {
        let nullable = |value: &Option<String>| {
            value
                .as_ref()
                .map_or(Json::Null, |text| Json::String(text.clone()))
        };
        let groups = (self.groups.iter())
            .map(|group| {
                Json::object([
                    ("id", Json::String(group.id.clone())),
                    ("name", Json::String(group.name.clone())),
                    ("parent", nullable(&group.parent)),
                ])
            })
            .collect();
        let connections = (self.connections.iter())
            .map(|record| {
                Json::object([
                    ("id", Json::String(record.id.clone())),
                    ("name", Json::String(record.name.clone())),
                    ("host", Json::String(record.host.clone())),
                    ("user", Json::String(record.user.clone())),
                    (
                        "port",
                        record
                            .port
                            .map_or(Json::Null, |port| Json::Number(f64::from(port))),
                    ),
                    ("alias", nullable(&record.alias)),
                    ("identityFile", nullable(&record.identity_file)),
                    ("group", nullable(&record.group)),
                ])
            })
            .collect();
        let mut text = Json::object([
            ("version", Json::Number(1.0)),
            ("groups", Json::Array(groups)),
            ("connections", Json::Array(connections)),
        ])
        .write(2);
        text.push('\n');
        text
    }
}

/// 返回顶层对象中键 `key` 的数组；没有或不是数组时为空。
fn array_field<'a>(root: &'a std::collections::BTreeMap<String, Json>, key: &str) -> &'a [Json] {
    root.get(key).and_then(Json::as_array).unwrap_or(&[])
}

/// 返回对象中键 `key` 的非空文本，去掉两端的空白。
fn text_field(fields: &std::collections::BTreeMap<String, Json>, key: &str) -> Option<String> {
    let text = fields.get(key)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// 返回对象中键 `port` 的端口号；缺失、不是 1 到 65535 的整数时为 `None`。
fn port_field(fields: &std::collections::BTreeMap<String, Json>) -> Option<u16> {
    let value = fields.get("port")?;
    if let Some(number) = value.as_number() {
        return (number.fract() == 0.0 && (1.0..=65535.0).contains(&number))
            .then_some(number as u16);
    }
    value
        .as_str()?
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
}

impl Connections {
    /// 返回标识为 `id` 的连接。
    pub fn connection(&self, id: &str) -> Option<&ConnectionRecord> {
        self.connections.iter().find(|record| record.id == id)
    }

    /// 返回标识为 `id` 的分组。
    pub fn group(&self, id: &str) -> Option<&ConnectionGroup> {
        self.groups.iter().find(|group| group.id == id)
    }

    /// 返回一个新的连接标识：已有 `c` 加数字的标识中最大的序号加一。
    pub fn new_connection_id(&self) -> String {
        next_id(
            'c',
            self.connections.iter().map(|record| record.id.as_str()),
        )
    }

    /// 返回一个新的分组标识：已有 `g` 加数字的标识中最大的序号加一。
    pub fn new_group_id(&self) -> String {
        next_id('g', self.groups.iter().map(|group| group.id.as_str()))
    }

    /// 删除一条连接并返回被删的记录。
    pub fn remove_connection(&mut self, id: &str) -> Option<ConnectionRecord> {
        let at = self.connections.iter().position(|record| record.id == id)?;
        Some(self.connections.remove(at))
    }

    /// 删除一个分组：它的连接移到顶层未分组，它的子分组也变成顶层分组。
    pub fn remove_group(&mut self, id: &str) -> bool {
        let Some(at) = self.groups.iter().position(|group| group.id == id) else {
            return false;
        };
        self.groups.remove(at);
        for group in &mut self.groups {
            if group.parent.as_deref() == Some(id) {
                group.parent = None;
            }
        }
        for record in &mut self.connections {
            if record.group.as_deref() == Some(id) {
                record.group = None;
            }
        }
        true
    }

    /// 把连接移到分组 `group`（`None` 是顶层未分组）；分组不存在或连接不存在时返回 `false`。
    pub fn move_connection(&mut self, id: &str, group: Option<&str>) -> bool {
        if group.is_some_and(|group| !self.groups.iter().any(|known| known.id == group)) {
            return false;
        }
        let Some(record) = self.connections.iter_mut().find(|record| record.id == id) else {
            return false;
        };
        record.group = group.map(str::to_owned);
        true
    }

    /// 把分组 `id` 移到 `parent` 之下（`None` 是顶层）；分组不存在、目标是它自己或它的后代时
    /// 返回 `false`。
    pub fn move_group(&mut self, id: &str, parent: Option<&str>) -> bool {
        if let Some(parent) = parent {
            if parent == id || !self.groups.iter().any(|group| group.id == parent) {
                return false;
            }
            let mut cursor = Some(parent);
            while let Some(at) = cursor {
                if at == id {
                    return false;
                }
                cursor = (self.groups.iter().find(|group| group.id == at))
                    .and_then(|group| group.parent.as_deref());
            }
        }
        let Some(group) = self.groups.iter_mut().find(|group| group.id == id) else {
            return false;
        };
        group.parent = parent.map(str::to_owned);
        true
    }

    /// 丢弃指向不存在的分组的引用；分组的上级链成环或缺失时，这个分组回到顶层。
    pub fn prune(&mut self) {
        let ids: std::collections::BTreeSet<String> =
            (self.groups.iter()).map(|group| group.id.clone()).collect();
        for record in &mut self.connections {
            if record
                .group
                .as_ref()
                .is_some_and(|group| !ids.contains(group))
            {
                record.group = None;
            }
        }
        let parents: std::collections::BTreeMap<String, Option<String>> = (self.groups.iter())
            .map(|group| (group.id.clone(), group.parent.clone()))
            .collect();
        let mut fixed = Vec::new();
        for group in &self.groups {
            let mut seen = std::collections::BTreeSet::new();
            let mut cursor = group.parent.as_deref();
            let mut ok = true;
            while let Some(at) = cursor {
                if at == group.id || !seen.insert(at) || !parents.contains_key(at) {
                    ok = false;
                    break;
                }
                cursor = parents.get(at).and_then(|parent| parent.as_deref());
            }
            if !ok {
                fixed.push(group.id.clone());
            }
        }
        for id in fixed {
            if let Some(group) = self.groups.iter_mut().find(|group| group.id == id) {
                group.parent = None;
            }
        }
    }
}

/// 返回新的标识：`prefix` 加数字的标识中最大的序号加一。
fn next_id<'a>(prefix: char, ids: impl Iterator<Item = &'a str>) -> String {
    let max = (ids.filter_map(|id| (id.strip_prefix(prefix))?.parse::<u64>().ok())).max();
    format!("{prefix}{}", max.unwrap_or(0) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Connections {
        Connections {
            groups: vec![
                ConnectionGroup {
                    id: "g1".to_owned(),
                    name: "实验室".to_owned(),
                    parent: None,
                },
                ConnectionGroup {
                    id: "g2".to_owned(),
                    name: "数据库".to_owned(),
                    parent: Some("g1".to_owned()),
                },
            ],
            connections: vec![ConnectionRecord {
                id: "c1".to_owned(),
                name: "测试机".to_owned(),
                host: "192.168.222.132".to_owned(),
                user: "ops01".to_owned(),
                port: Some(22),
                alias: Some("stage0".to_owned()),
                identity_file: Some(r"C:\Users\you\.ssh\id_ed25519".to_owned()),
                group: Some("g2".to_owned()),
            }],
        }
    }

    #[test]
    fn round_trips_through_json() {
        let original = sample();
        assert_eq!(Connections::parse(&original.to_json()), original);
        assert!(
            original
                .to_json()
                .contains(r#""identityFile": "C:\\Users\\you\\.ssh\\id_ed25519""#)
        );
    }

    #[test]
    fn rejects_garbage_and_invalid_records() {
        assert_eq!(Connections::parse("not json"), Connections::default());
        let text = r#"{"groups":[{"id":"g1","name":"组"},{"id":"g1","name":"重复"}],
            "connections":[{"id":"c1","name":"缺主机","user":"u"},
            {"id":"c2","name":"好","host":"example.com","user":"u","port":0},
            {"id":"c3","name":"好","host":"example.com","user":"u","port":"2200"}]}"#;
        let loaded = Connections::parse(text);
        assert_eq!(loaded.groups.len(), 1);
        assert_eq!(loaded.connections.len(), 2);
        assert_eq!(loaded.connections[0].port, None);
        assert_eq!(loaded.connections[1].port, Some(2200));
    }

    #[test]
    fn removing_a_group_moves_members_to_the_top() {
        let mut list = sample();
        assert!(list.remove_group("g1"));
        assert!(list.group("g1").is_none());
        assert_eq!(list.group("g2").unwrap().parent, None);
        assert_eq!(list.connection("c1").unwrap().group, Some("g2".to_owned()));
        assert!(list.remove_group("g2"));
        assert_eq!(list.connection("c1").unwrap().group, None);
    }

    #[test]
    fn moving_a_group_into_its_descendant_is_refused() {
        let mut list = sample();
        assert!(!list.move_group("g1", Some("g2")));
        assert!(list.move_group("g2", None));
        assert_eq!(list.group("g2").unwrap().parent, None);
        assert!(list.move_group("g2", Some("g1")));
        assert_eq!(list.group("g2").unwrap().parent, Some("g1".to_owned()));
    }

    #[test]
    fn ids_continue_after_the_largest_number() {
        let list = sample();
        assert_eq!(list.new_connection_id(), "c2");
        assert_eq!(list.new_group_id(), "g3");
    }

    #[test]
    fn cyclic_parents_return_to_the_top() {
        let text = r#"{"groups":[{"id":"g1","name":"a","parent":"g2"},
            {"id":"g2","name":"b","parent":"g1"},
            {"id":"g3","name":"c","parent":"missing"}],
            "connections":[{"id":"c1","name":"x","host":"h","user":"u","group":"missing"}]}"#;
        let loaded = Connections::parse(text);
        assert!(loaded.groups.iter().all(|group| group.parent.is_none()));
        assert_eq!(loaded.connections[0].group, None);
    }
}
