use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CachedCredential {
    pub access_token: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct CredentialFile {
    #[serde(default)]
    credentials: BTreeMap<String, CachedCredential>,
}

fn credentials_path() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let home =
        dirs::home_dir().ok_or_else(|| io::Error::other("failed to determine home directory"))?;
    Ok(home.join(".worshipviewer").join("credentials.json"))
}

fn cache_key(base_url: &str) -> String {
    url::Url::parse(base_url)
        .map(|url| url.to_string().trim_end_matches('/').to_owned())
        .unwrap_or_else(|_| base_url.trim().trim_end_matches('/').to_owned())
}

fn read_file(path: &PathBuf) -> Result<CredentialFile, Box<dyn std::error::Error>> {
    match fs::read_to_string(path) {
        Ok(contents) => {
            let file = serde_json::from_str(&contents)?;
            Ok(file)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(CredentialFile::default()),
        Err(error) => Err(Box::new(error)),
    }
}

pub fn load_for_base_url(
    base_url: &str,
) -> Result<Option<CachedCredential>, Box<dyn std::error::Error>> {
    let path = credentials_path()?;
    if let Some(directory) = path.parent().filter(|directory| directory.exists()) {
        set_private_directory(directory)?;
    }
    #[cfg(unix)]
    if path.exists() {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    let mut file = read_file(&path)?;
    let key = cache_key(base_url);
    let Some(credential) = file.credentials.remove(&key) else {
        return Ok(None);
    };
    if credential.expires_at <= Utc::now() {
        return Ok(None);
    }
    Ok(Some(credential))
}

pub fn save_for_base_url(
    base_url: &str,
    credential: CachedCredential,
) -> Result<(), Box<dyn std::error::Error>> {
    let path = credentials_path()?;
    let directory = path.parent().expect("credentials path has a parent");
    fs::create_dir_all(directory)?;
    set_private_directory(directory)?;
    let mut file = read_file(&path)?;
    file.credentials.insert(cache_key(base_url), credential);
    write_file_atomically(&path, &file)
}

pub fn remove_for_base_url(base_url: &str) -> Result<(), Box<dyn std::error::Error>> {
    let path = credentials_path()?;
    if let Some(directory) = path.parent().filter(|directory| directory.exists()) {
        set_private_directory(directory)?;
    }
    let mut file = read_file(&path)?;
    file.credentials.remove(&cache_key(base_url));
    if file.credentials.is_empty() {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(Box::new(error)),
        }
        return Ok(());
    }
    let directory = path.parent().expect("credentials path has a parent");
    fs::create_dir_all(directory)?;
    set_private_directory(directory)?;
    write_file_atomically(&path, &file)
}

fn write_file_atomically(
    path: &PathBuf,
    file: &CredentialFile,
) -> Result<(), Box<dyn std::error::Error>> {
    let contents = serde_json::to_vec_pretty(file)?;
    let temp_path = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(&temp_path)?;
    output.write_all(&contents)?;
    output.sync_all()?;
    #[cfg(windows)]
    if path.exists() {
        fs::remove_file(path)?;
    }
    fs::rename(&temp_path, path)?;
    set_private_file(path)?;
    Ok(())
}

fn set_private_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn set_private_file(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
