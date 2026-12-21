//! 非秘密字段的搜索与筛选。
//!
//! 搜索永远不会读取 `Credential::password`、`Credential::totp` 或
//! `Credential::api_token`，即使调用方把其中的文本当作关键词也不会匹配。

use crate::model::{Credential, Target, VaultData};

/// 搜索与筛选条件。
///
/// - `text`：按空白分词，所有词都必须命中（AND），大小写不敏感；每个词只需命中
///   候选对象可搜索字段中的任意一个。
/// - `environment` / `platform`：`Some` 时要求所属目标的环境/平台在去首尾空白后
///   大小写不敏感地等于该值；`None` 或纯空白表示不筛选该维度。
/// - `tags`：每个标签都必须存在（AND），大小写不敏感，忽略首尾空白与空项。
///
/// 目标的可搜索字段：名称、地址、环境、平台、备注、标签。
/// 凭据的可搜索字段：显示名、用户名、备注、标签、`SSH` 路径、证书路径，以及
/// 每个所属目标的可搜索字段。密码、`TOTP` 与 `API` 令牌永不参与搜索。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VaultQuery {
    /// 空白分隔的搜索词；空字符串表示不限制文本。
    pub text: String,
    /// 环境精确筛选（去首尾空白、大小写不敏感）。
    pub environment: Option<String>,
    /// 系统平台精确筛选（去首尾空白、大小写不敏感）。
    pub platform: Option<String>,
    /// 标签筛选，每个标签都必须出现在所属目标上（对凭据）或本身上（对目标）。
    pub tags: Vec<String>,
}

impl VaultQuery {
    /// 创建仅含文本条件的查询，其余条件为空。
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// 把文本按空白分词并转小写。
fn lowercase_tokens(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_lowercase).collect()
}

/// 把筛选环境或平台规范化为小写非空文本；纯空白视为未筛选。
fn normalized_filter(filter: &Option<String>) -> Option<String> {
    filter
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_lowercase)
}

/// 把标签筛选条件规范化：去首尾空白、转小写、忽略空项并去重。
fn normalized_tags(tags: &[String]) -> Vec<String> {
    let mut normalized: Vec<String> = Vec::new();
    for tag in tags {
        let tag = tag.trim().to_lowercase();
        if !tag.is_empty() && !normalized.contains(&tag) {
            normalized.push(tag);
        }
    }
    normalized
}

/// 环境/平台筛选：未筛选时为真，否则要求大小写不敏感地相等。
fn field_matches(filter: Option<&str>, value: &str) -> bool {
    match filter {
        Some(filter) => value.trim().to_lowercase() == filter,
        None => true,
    }
}

/// 每个搜索词都必须在小写化后的任一字段中出现。
fn matches_tokens<'a>(fields: impl IntoIterator<Item = &'a str>, tokens: &[String]) -> bool {
    if tokens.is_empty() {
        return true;
    }
    let haystacks: Vec<String> = fields.into_iter().map(str::to_lowercase).collect();
    tokens
        .iter()
        .all(|token| haystacks.iter().any(|haystack| haystack.contains(token)))
}

/// 目标的可搜索字段：名称、地址、环境、平台、备注、标签。
fn target_fields(target: &Target) -> impl Iterator<Item = &str> {
    [
        target.name.as_str(),
        target.environment.as_str(),
        target.platform.as_str(),
        target.notes.as_str(),
    ]
    .into_iter()
    .chain(target.addresses.iter().map(String::as_str))
    .chain(target.tags.iter().map(String::as_str))
}

/// 凭据自身的可搜索字段：显示名、用户名、备注、标签、`SSH` 路径、证书路径。
fn credential_own_fields(credential: &Credential) -> impl Iterator<Item = &str> {
    [
        credential.name.as_str(),
        credential.username.as_str(),
        credential.notes.as_str(),
        credential.ssh_key_path.as_str(),
        credential.cert_path.as_str(),
    ]
    .into_iter()
    .chain(credential.tags.iter().map(String::as_str))
}

/// 目标是否满足环境、平台与标签筛选（不检查文本）。
fn target_matches_filters(
    target: &Target,
    environment: Option<&str>,
    platform: Option<&str>,
    tags: &[String],
) -> bool {
    field_matches(environment, &target.environment)
        && field_matches(platform, &target.platform)
        && tags.iter().all(|wanted| {
            target
                .tags
                .iter()
                .any(|tag| tag.trim().to_lowercase() == *wanted)
        })
}

impl VaultData {
    /// 返回文本、环境、平台、标签全部命中的目标，保持原有顺序。
    ///
    /// # Examples
    ///
    /// ```
    /// use winc_vault::{VaultData, VaultQuery};
    ///
    /// let mut data = VaultData::new();
    /// let id = data.add_target(" 生产数据库 ").expect("创建目标");
    /// let mut target = data.target(&id).expect("目标存在").clone();
    /// target.environment = "Prod".into();
    /// target.tags = vec!["Critical".into(), "critical".into()];
    /// data.upsert_target(target).expect("更新目标");
    ///
    /// let query = VaultQuery {
    ///     environment: Some("prod".into()),
    ///     tags: vec!["CRITICAL".into()],
    ///     ..VaultQuery::default()
    /// };
    /// let found = data.find_targets(&query);
    /// assert_eq!(found.len(), 1);
    /// assert_eq!(found[0].name, "生产数据库");
    /// ```
    pub fn find_targets(&self, query: &VaultQuery) -> Vec<&Target> {
        let tokens = lowercase_tokens(&query.text);
        let environment = normalized_filter(&query.environment);
        let platform = normalized_filter(&query.platform);
        let tags = normalized_tags(&query.tags);
        self.targets
            .iter()
            .filter(|target| {
                target_matches_filters(target, environment.as_deref(), platform.as_deref(), &tags)
                    && matches_tokens(target_fields(target), &tokens)
            })
            .collect()
    }
}

impl VaultData {
    /// 返回满足条件的凭据，保持原有顺序。
    ///
    /// 文本搜索范围包括凭据自身的显示名、用户名、备注、标签、`SSH` 路径、证书路径，
    /// 再加上全部所属目标的可搜索字段（名称、地址、环境、平台、备注、标签）；每个词
    /// 只需在任意一个可搜索字段中命中。环境、平台、标签筛选要求至少有一个所属目标
    /// 同时满足全部这些条件；没有任何环境/平台/标签筛选时，未关联目标的凭据也可命中。
    /// 密码、`TOTP` 与 `API` 令牌不参与文本搜索。
    pub fn find_credentials(&self, query: &VaultQuery) -> Vec<&Credential> {
        let tokens = lowercase_tokens(&query.text);
        let environment = normalized_filter(&query.environment);
        let platform = normalized_filter(&query.platform);
        let tags = normalized_tags(&query.tags);
        let has_target_filters = environment.is_some() || platform.is_some() || !tags.is_empty();
        self.credentials
            .iter()
            .filter(|credential| {
                let targets_ok = !has_target_filters
                    || self.targets.iter().any(|target| {
                        target.credential_ids.iter().any(|id| id == &credential.id)
                            && target_matches_filters(
                                target,
                                environment.as_deref(),
                                platform.as_deref(),
                                &tags,
                            )
                    });
                if !targets_ok {
                    return false;
                }
                let owners = self.targets_for_credential(&credential.id);
                matches_tokens(
                    credential_own_fields(credential)
                        .chain(owners.iter().flat_map(|target| target_fields(target))),
                    &tokens,
                )
            })
            .collect()
    }
}
