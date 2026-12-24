use crate::config::{optional, setting};
use anyhow::Result;
use redis::{Client, IntoConnectionInfo, aio::ConnectionManager};
use serde_json::Value;

#[derive(Clone)]
pub struct Bus {
    pub client: Client,
    pub write: ConnectionManager,
    pub reader: Client,
    pub read: ConnectionManager,
}

fn connect(addr: String) -> Result<Client> {
    let url = if addr.contains("://") {
        addr
    } else {
        format!("redis://{addr}/")
    };
    let mut info = url.into_connection_info()?;
    if let Some(password) = optional("REDISPASSWORD") {
        info.redis.password = Some(password);
    }
    if let Some(user) = optional("REDISUSERNAME") {
        info.redis.username = Some(user);
    }
    Ok(Client::open(info)?)
}

impl Bus {
    pub async fn new() -> Result<Self> {
        let client = connect(setting("REDISHOST", "127.0.0.1:6379"))?;
        let write = client.get_connection_manager().await?;
        let (reader, read) = if let Some(host) = optional("LOCALREDISHOST") {
            let r = connect(host)?;
            let c = r.get_connection_manager().await?;
            (r, c)
        } else {
            (client.clone(), write.clone())
        };
        Ok(Self {
            client,
            write,
            reader,
            read,
        })
    }
    pub async fn update(
        &self,
        key: &str,
        topic: &str,
        ttl: u64,
        value: &impl serde::Serialize,
    ) -> Result<()> {
        let payload = serde_json::to_vec(value)?;
        redis::pipe()
            .atomic()
            .set_ex(key, &payload, ttl)
            .ignore()
            .publish(topic, &payload)
            .ignore()
            .query_async::<()>(&mut self.write.clone())
            .await?;
        Ok(())
    }

    pub async fn scan(&self, pattern: &str) -> Result<Vec<String>> {
        let mut cursor = 0u64;
        let mut keys = vec![];
        loop {
            let (next, mut page): (u64, Vec<String>) = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(pattern)
                .arg("COUNT")
                .arg(500)
                .query_async(&mut self.read.clone())
                .await?;
            keys.append(&mut page);
            cursor = next;
            if cursor == 0 {
                break;
            }
        }
        keys.sort_unstable();
        keys.dedup();
        Ok(keys)
    }
    pub async fn values(&self, pattern: &str) -> Result<Vec<Value>> {
        let keys = self.scan(pattern).await?;
        if keys.is_empty() {
            return Ok(vec![]);
        }
        let rows: Vec<Option<String>> = redis::cmd("MGET")
            .arg(keys)
            .query_async(&mut self.read.clone())
            .await?;
        Ok(rows
            .into_iter()
            .flatten()
            .map(|s| serde_json::from_str(&s))
            .collect::<serde_json::Result<_>>()?)
    }
}
