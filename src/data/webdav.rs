//! HTTPS WebDAV: no automatic redirects, no background uploads, no plaintext on disk.
//! Binary layout v1: magic || salt (16) || nonce (12) || ciphertext || GCM tag.
use crate::sync::SyncPayload;
use anyhow::{Result, anyhow, ensure};
use reqwest::blocking::Client;
use reqwest::{Url, header, redirect};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use std::io::Read;
use std::num::NonZeroU32;
use std::time::Duration;

const MAGIC: &[u8; 8] = b"FPDAV01\0";
const HEADER: usize = 8 + 16 + 12;
const LIMIT: usize = 8 * 1024 * 1024;

fn key(password: &str, salt: &[u8]) -> Result<LessSafeKey> {
    ensure!(password.chars().count() >= 12, "备份口令至少需要 12 个字符");
    let mut bytes = [0; 32];
    pbkdf2::derive(
        PBKDF2_HMAC_SHA256,
        NonZeroU32::new(600_000).unwrap(),
        salt,
        password.as_bytes(),
        &mut bytes,
    );
    let key = UnboundKey::new(&AES_256_GCM, &bytes).map_err(|_| anyhow!("初始化备份加密失败"))?;
    Ok(LessSafeKey::new(key))
}

fn seal(password: &str, mut data: Vec<u8>) -> Result<Vec<u8>> {
    ensure!(
        data.len() <= LIMIT - HEADER - AES_256_GCM.tag_len(),
        "备份大于 8 MiB"
    );
    let mut out = vec![0; HEADER];
    out[..8].copy_from_slice(MAGIC);
    SystemRandom::new()
        .fill(&mut out[8..])
        .map_err(|_| anyhow!("无法初始化随机数"))?;
    let nonce =
        Nonce::try_assume_unique_for_key(&out[24..]).map_err(|_| anyhow!("随机数长度错误"))?;
    key(password, &out[8..24])?
        .seal_in_place_append_tag(nonce, Aad::from(out.as_slice()), &mut data)
        .map_err(|_| anyhow!("加密失败"))?;
    out.extend(data);
    Ok(out)
}

fn open(password: &str, data: &mut [u8]) -> Result<SyncPayload> {
    ensure!(
        data.starts_with(MAGIC) && (HEADER + AES_256_GCM.tag_len()..=LIMIT).contains(&data.len()),
        "备份格式不受支持或文件不完整"
    );
    let (head, body) = data.split_at_mut(HEADER);
    let nonce = Nonce::try_assume_unique_for_key(&head[24..]).map_err(|_| anyhow!("备份头无效"))?;
    let clear = key(password, &head[8..24])?
        .open_in_place(nonce, Aad::from(&head[..]), body)
        .map_err(|_| anyhow!("备份口令错误或文件损坏，未导入"))?;
    let payload: SyncPayload =
        serde_json::from_slice(clear).map_err(|_| anyhow!("无法读取备份内容"))?;
    ensure!(matches!(payload.version, 1 | 2), "备份版本不兼容");
    Ok(payload)
}

fn parse_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw.trim()).map_err(|_| anyhow!("请输入完整 HTTPS 文件地址"))?;
    ensure!(
        url.scheme() == "https"
            && url.has_host()
            && !url.path().ends_with('/')
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "仅支持 HTTPS 文件地址，请单独填写账号密码，不使用查询参数"
    );
    Ok(url)
}

// Do not derive Debug, Clone or Serialize on this short-lived credentials object.
pub(crate) struct WebDav {
    pub url: String,
    pub username: String,
    pub password: String,
    pub passphrase: String,
}

impl WebDav {
    pub fn transfer(self, upload: Option<SyncPayload>) -> Result<Option<SyncPayload>> {
        let url = parse_url(&self.url)?;
        ensure!(
            !self.username.trim().is_empty() && !self.password.is_empty(),
            "请填写 WebDAV 用户名和密码"
        );
        ensure!(
            self.password != self.passphrase,
            "备份口令请勿与 WebDAV 密码相同"
        );
        let client = Client::builder()
            .https_only(true)
            .redirect(redirect::Policy::none())
            .timeout(Duration::from_secs(40))
            .build()?;
        let request = if let Some(ref payload) = upload {
            let bytes = seal(&self.passphrase, serde_json::to_vec(payload)?)?;
            // Do not replace a previous backup even if two clients upload simultaneously.
            client
                .put(url)
                .header(header::IF_NONE_MATCH, "*")
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(bytes)
        } else {
            client.get(url)
        };
        let response = request
            .basic_auth(self.username.trim(), Some(&self.password))
            .send()
            .map_err(|e| e.without_url())?;
        let status = response.status();
        ensure!(
            status.as_u16() != 412,
            "远程文件已存在，请更换文件名以保留旧备份"
        );
        ensure!(
            status.is_success(),
            "WebDAV 请求失败，HTTP {}",
            status.as_u16()
        );
        if upload.is_some() {
            return Ok(None);
        }
        let mut data = Vec::new();
        response
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut data)
            .map_err(|_| anyhow!("读取远程备份失败"))?;
        Ok(Some(open(&self.passphrase, &mut data)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_backup_roundtrip_and_tamper_detection() {
        let pass = "only for the test";
        let payload = SyncPayload::from_settings(&crate::model::AppSettings::default());
        let mut bytes = seal(pass, serde_json::to_vec(&payload).unwrap()).unwrap();
        let mut damaged = bytes.clone();
        damaged[HEADER] ^= 1;
        assert!(open(pass, &mut damaged).is_err());
        let decoded = open(pass, &mut bytes).unwrap();
        assert_eq!(
            serde_json::to_value(decoded).unwrap(),
            serde_json::to_value(payload).unwrap()
        );
        assert!(open(pass, &mut []).is_err());
    }

    #[test]
    fn requires_https_and_separate_credentials() {
        for url in [
            "http://dav.example/file",
            "https://user:pw@dav.example/file",
            "https://dav.example/folder/",
            "https://dav.example/file?token=x",
        ] {
            assert!(parse_url(url).is_err());
        }
        assert!(parse_url("https://dav.example/backup.flow").is_ok());
    }
}
