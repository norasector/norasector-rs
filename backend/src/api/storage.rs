use crate::config::{optional, setting};
use anyhow::{Context, Result, ensure};
use s3::{Bucket, Region, creds::Credentials};
use std::path::PathBuf;
use tokio::fs;
use uuid::Uuid;

pub enum Storage {
    Local(PathBuf),
    Object {
        bucket: Box<Bucket>,
        prefix: String,
        base: String,
    },
}
impl Storage {
    pub fn new() -> Result<Self> {
        let Some(key) = optional("SPACESKEY").or_else(|| optional("AWS_ACCESS_KEY_ID")) else {
            ensure!(
                optional("RECORDINGBUCKET").is_none() && optional("BUCKET_NAME").is_none(),
                "missing storage key"
            );
            return Ok(Self::Local(
                setting("RECORDING_DIR", "local/recordings").into(),
            ));
        };
        let secret = optional("SPACESSECRET")
            .or_else(|| optional("AWS_SECRET_ACCESS_KEY"))
            .context("missing storage secret")?;
        let endpoint = if optional("SPACESKEY").is_some() {
            setting("SPACESENDPOINT", "https://sfo3.digitaloceanspaces.com")
        } else {
            setting("AWS_ENDPOINT_URL_S3", "https://fly.storage.tigris.dev")
        };
        let name = optional("RECORDINGBUCKET")
            .or_else(|| optional("BUCKET_NAME"))
            .context("missing bucket name")?;
        let credentials = Credentials::new(
            Some(&key),
            Some(&secret),
            None,
            optional("AWS_SESSION_TOKEN").as_deref(),
            None,
        )?;
        let region = Region::Custom {
            region: setting("AWS_REGION", "us-east-1"),
            endpoint,
        };
        let mut bucket = Bucket::new(&name, region, credentials)?.with_path_style();
        // Some providers disable object ACLs entirely. Leave permissions to the
        // bucket unless the operator explicitly opts into public recordings.
        if let Some(acl) = optional("RECORDINGACL") {
            ensure!(
                acl == "public-read",
                "RECORDINGACL must be public-read or unset"
            );
            bucket.add_header("x-amz-acl", "public-read");
        }
        let base =
            optional("RECORDINGCDNURL").context("set RECORDINGCDNURL to the public bucket URL")?;
        Ok(Self::Object {
            bucket,
            base,
            prefix: setting("RECORDINGPREFIX", "prod"),
        })
    }
    pub async fn put(&self, path: &str, audio: &[u8]) -> Result<String> {
        match self {
            Self::Local(dir) => {
                let dest = dir.join(path);
                fs::create_dir_all(dest.parent().context("missing parent")?).await?;
                let tmp = dest.with_extension(Uuid::new_v4().to_string());
                fs::write(&tmp, audio).await?;
                fs::rename(tmp, dest).await?;
                Ok(format!(
                    "{}/{path}",
                    setting("RECORDINGCDNURL", "/media").trim_end_matches('/')
                ))
            }
            Self::Object {
                bucket,
                base,
                prefix,
            } => {
                let key = format!("{}/{path}", prefix.trim_matches('/'));
                let result = bucket
                    .put_object_with_content_type(&key, audio, "audio/mp4")
                    .await?;
                ensure!(
                    (200..300).contains(&result.status_code()),
                    "storage returned {}",
                    result.status_code()
                );
                Ok(format!(
                    "{}/{}",
                    base.trim_end_matches('/'),
                    key.trim_start_matches('/')
                ))
            }
        }
    }
}
