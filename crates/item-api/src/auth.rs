//! 统一身份验签：只验签不查库，口径复用 contracts 的 validate_at。
//! JWKS 按 kid 缓存并支持轮换；能力卡券还需额外查撤销状态（默认拒绝）。

use std::collections::HashMap;
use std::sync::RwLock;

use chrono::Utc;
use drafftink_contracts::{AccessClaims, Actor, CapabilityClaims};
use item_ports::ItemError;
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use reqwest::Client;
use serde::Deserialize;

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kid: String,
    n: String,
    e: String,
    alg: Option<String>,
    #[serde(rename = "use")]
    use_: Option<String>,
}

pub struct JwksVerifier {
    client: Client,
    jwks_url: String,
    issuer: String,
    audience: String,
    keys: RwLock<HashMap<String, DecodingKey>>,
}

impl JwksVerifier {
    pub fn new(
        jwks_url: impl Into<String>,
        issuer: impl Into<String>,
        audience: impl Into<String>,
    ) -> Self {
        Self {
            client: Client::new(),
            jwks_url: jwks_url.into(),
            issuer: issuer.into(),
            audience: audience.into(),
            keys: RwLock::new(HashMap::new()),
        }
    }

    pub async fn refresh(&self) -> Result<(), ItemError> {
        let response = self
            .client
            .get(&self.jwks_url)
            .send()
            .await
            .map_err(|_| ItemError::Unauthorized)?;
        let jwks = response
            .json::<Jwks>()
            .await
            .map_err(|_| ItemError::Unauthorized)?;
        let mut keys = self.keys.write().map_err(|_| ItemError::Internal)?;
        for jwk in jwks.keys {
            if jwk.alg.as_deref() != Some("RS256") {
                continue;
            }
            if jwk.use_.as_deref() == Some("enc") {
                continue;
            }
            let key = DecodingKey::from_rsa_components(&jwk.n, &jwk.e)
                .map_err(|_| ItemError::Unauthorized)?;
            keys.insert(jwk.kid, key);
        }
        Ok(())
    }

    fn cached_key(&self, kid: &str) -> Option<DecodingKey> {
        self.keys.read().ok()?.get(kid).cloned()
    }

    fn validation() -> Validation {
        let mut validation = Validation::new(Algorithm::RS256);
        // exp / aud / iss 统一交给 claims.validate_at，避免两套口径漂移。
        validation.validate_exp = false;
        validation.validate_aud = false;
        validation
    }

    pub async fn verify_access(&self, token: &str) -> Result<Actor, ItemError> {
        let header = decode_header(token).map_err(|_| ItemError::Unauthorized)?;
        let kid = header.kid.ok_or(ItemError::Unauthorized)?;
        let key = match self.cached_key(&kid) {
            Some(key) => key,
            None => {
                self.refresh().await?;
                self.cached_key(&kid).ok_or(ItemError::Unauthorized)?
            }
        };
        let claims = decode::<AccessClaims>(token, &key, &Self::validation())
            .map_err(|_| ItemError::Unauthorized)?
            .claims;
        claims
            .validate_at(Utc::now(), Some(&self.audience), Some(&self.issuer))
            .map_err(ItemError::from)
    }

    pub async fn verify_capability(
        &self,
        token: &str,
        expected_audience: &str,
        resource: Option<&str>,
    ) -> Result<CapabilityClaims, ItemError> {
        let header = decode_header(token).map_err(|_| ItemError::CapabilityExpired)?;
        let kid = header.kid.ok_or(ItemError::CapabilityExpired)?;
        let key = match self.cached_key(&kid) {
            Some(key) => key,
            None => {
                self.refresh().await?;
                self.cached_key(&kid).ok_or(ItemError::CapabilityExpired)?
            }
        };
        let claims = decode::<CapabilityClaims>(token, &key, &Self::validation())
            .map_err(|_| ItemError::CapabilityExpired)?
            .claims;
        claims
            .validate_at(Utc::now(), expected_audience, resource)
            .map_err(ItemError::from)?;
        Ok(claims)
    }

    #[allow(dead_code)]
    pub fn audience(&self) -> &str {
        &self.audience
    }
}

/// 卡券撤销状态：签名有效不等于卡券仍有效。撤销状态以 drafftink-id 为准。
#[async_trait::async_trait]
pub trait RevocationChecker: Send + Sync {
    async fn is_revoked(&self, jti: &str) -> Result<bool, ItemError>;
}

/// 身份源查询器。服务账号 token 由 SHARING_ID_SERVICE_TOKEN 注入；
/// 未配置时一律视为已撤销，避免把无法验证的卡券当作有效。
pub struct IdRevocationChecker {
    client: Client,
    base_url: String,
    service_token: Option<String>,
}

impl IdRevocationChecker {
    pub fn new(base_url: impl Into<String>, service_token: Option<String>) -> Self {
        Self {
            client: Client::new(),
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            service_token,
        }
    }

    /// 代理签发票据，失败原因不回传身份源原始错误（避免泄露内部信息）。
    pub async fn issue_capability(
        &self,
        caller_token: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ItemError> {
        let response = self
            .client
            .post(format!("{}/api/id/capabilities", self.base_url))
            .bearer_auth(caller_token)
            .json(body)
            .send()
            .await
            .map_err(|_| ItemError::CapabilityExpired)?;
        if !response.status().is_success() {
            return Err(ItemError::CapabilityExpired);
        }
        response
            .json::<serde_json::Value>()
            .await
            .map_err(|_| ItemError::CapabilityExpired)
    }
}

#[async_trait::async_trait]
impl RevocationChecker for IdRevocationChecker {
    async fn is_revoked(&self, jti: &str) -> Result<bool, ItemError> {
        let Some(token) = self.service_token.as_deref() else {
            return Ok(true);
        };
        let response = self
            .client
            .get(format!("{}/api/id/capabilities/{jti}", self.base_url))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| ItemError::CapabilityExpired)?;
        if !response.status().is_success() {
            return Ok(true);
        }
        let payload: serde_json::Value = response
            .json()
            .await
            .map_err(|_| ItemError::CapabilityExpired)?;
        Ok(payload
            .get("revokedAt")
            .is_some_and(|value| !value.is_null()))
    }
}

#[allow(dead_code)] // 无身份源可用时的显式默认拒绝实现，供测试与离线部署替换。
pub struct DenyAllRevocations;

#[async_trait::async_trait]
impl RevocationChecker for DenyAllRevocations {
    async fn is_revoked(&self, _jti: &str) -> Result<bool, ItemError> {
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_leaves_claims_check_to_contracts() {
        let validation = JwksVerifier::validation();
        assert!(!validation.validate_exp);
        assert!(!validation.validate_aud);
    }

    #[tokio::test]
    async fn missing_service_token_denies_all_capabilities() {
        let checker = IdRevocationChecker::new("http://127.0.0.1:1", None);
        assert!(checker.is_revoked("jti-1").await.unwrap());

        let deny = DenyAllRevocations;
        assert!(deny.is_revoked("jti-1").await.unwrap());
    }

    #[test]
    fn capability_claims_are_bound_to_audience_resource_and_time() {
        use chrono::TimeZone;
        let now = Utc.with_ymd_and_hms(2026, 12, 8, 12, 0, 0).unwrap();
        let claims = CapabilityClaims {
            aud: "sharing".to_owned(),
            sub: "teacher-1".to_owned(),
            jti: "jti-1".to_owned(),
            exp: now + chrono::Duration::minutes(10),
            scope: drafftink_contracts::Scope::new("school-1"),
            permission: drafftink_contracts::Capability::Viewer,
            resource: Some("paper-1".to_owned()),
        };
        assert!(claims.validate_at(now, "sharing", Some("paper-1")).is_ok());
        assert!(claims.validate_at(now, "im", Some("paper-1")).is_err());
        assert!(claims.validate_at(now, "sharing", Some("paper-2")).is_err());
        assert!(claims
            .validate_at(
                now + chrono::Duration::minutes(11),
                "sharing",
                Some("paper-1")
            )
            .is_err());
    }
}
