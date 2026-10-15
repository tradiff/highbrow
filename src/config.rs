use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Config {
    pub browsers: Vec<BrowserConfig>,
    pub default_browser: Option<String>, // Label of the default browser
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BrowserConfig {
    pub label: String,
    pub command: String,
    pub icon_name: String,
    pub patterns: Option<Vec<String>>,
}

#[derive(Debug)]
pub enum ConfigError {
    FileNotFound(PathBuf),
    ParseError(String),
    ValidationError(String),
    SaveError(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ConfigError::FileNotFound(path) => write!(f, "Config file not found: {:?}", path),
            ConfigError::ParseError(msg) => write!(f, "Failed to parse config: {}", msg),
            ConfigError::ValidationError(msg) => write!(f, "Config validation error: {}", msg),
            ConfigError::SaveError(msg) => write!(f, "Failed to save config: {}", msg),
        }
    }
}

impl Error for ConfigError {}

pub fn load_config() -> Result<Config, ConfigError> {
    let config_path = get_config_path();

    let config_str =
        fs::read_to_string(&config_path).map_err(|_| ConfigError::FileNotFound(config_path))?;

    let config: Config =
        toml::from_str(&config_str).map_err(|e| ConfigError::ParseError(e.to_string()))?;

    validate_config(&config)?;
    Ok(config)
}

pub fn load_config_or_default() -> Config {
    match load_config() {
        Ok(config) => config,
        Err(_) => create_default_config(),
    }
}

pub fn get_config_path() -> PathBuf {
    let home_dir = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    [home_dir.as_str(), ".config", "highbrow.toml"]
        .iter()
        .collect()
}

pub fn domain_pattern(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = regex::escape(&parsed.host()?.to_string()).replace(r"\-", "-");
    Some(format!(r"https?://{}(/.*)?", host))
}

pub fn remember_selection(
    config: &Config,
    browser: &BrowserConfig,
    pattern: &str,
) -> Result<(), ConfigError> {
    save_domain_rule(&get_config_path(), config, browser, pattern)
}

fn save_domain_rule(
    path: &Path,
    config: &Config,
    browser: &BrowserConfig,
    pattern: &str,
) -> Result<(), ConfigError> {
    // Read the latest file so saving a selection does not discard manual edits.
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            toml::to_string_pretty(config).map_err(|e| ConfigError::SaveError(e.to_string()))?
        }
        Err(error) => return Err(ConfigError::SaveError(error.to_string())),
    };
    let latest: Config =
        toml::from_str(&source).map_err(|e| ConfigError::ParseError(e.to_string()))?;
    validate_config(&latest)?;
    let mut document = source
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| ConfigError::ParseError(e.to_string()))?;
    let browsers = document["browsers"]
        .as_array_of_tables_mut()
        .ok_or_else(|| {
            ConfigError::ValidationError("Browsers must be an array of tables".to_string())
        })?;
    let selected_index = browsers
        .iter()
        .position(|entry| {
            entry["label"].as_str() == Some(&browser.label)
                && entry["command"].as_str() == Some(&browser.command)
        })
        .ok_or_else(|| {
            ConfigError::ValidationError("Selected browser is no longer configured".to_string())
        })?;
    let selected = browsers
        .get_mut(selected_index)
        .expect("Selected index was found in this unchanged browsers array");
    if !selected.contains_key("patterns") {
        selected["patterns"] = toml_edit::value(toml_edit::Array::new());
    }
    let patterns = selected["patterns"].as_array_mut().ok_or_else(|| {
        ConfigError::ValidationError("Browser patterns must be an array".to_string())
    })?;
    if !patterns.iter().any(|value| value.as_str() == Some(pattern)) {
        patterns.push(pattern);
    }
    for value in patterns.iter_mut() {
        let prefix = value
            .decor()
            .prefix()
            .and_then(|prefix| prefix.as_str())
            .unwrap_or_default();
        if !prefix.contains('\n') {
            let prefix = format!("\n    {}", prefix.trim_start());
            value.decor_mut().set_prefix(prefix);
        }
    }
    patterns.set_trailing_comma(true);
    let trailing = patterns.trailing().as_str().unwrap_or_default();
    if trailing.trim().is_empty() {
        patterns.set_trailing("\n");
    } else if !trailing.ends_with('\n') {
        let trailing = format!("{trailing}\n");
        patterns.set_trailing(trailing);
    }
    for (index, entry) in browsers.iter_mut().enumerate() {
        if index != selected_index
            && let Some(patterns) = entry
                .get_mut("patterns")
                .and_then(|item| item.as_array_mut())
        {
            for position in (0..patterns.len()).rev() {
                if patterns.get(position).and_then(|value| value.as_str()) != Some(pattern) {
                    continue;
                }
                let removed = patterns.remove(position);
                // TOML comments after a comma belong to the next value's prefix.
                // Keep them when deleting that value rather than losing nearby comments.
                let comments: String = [removed.decor().prefix(), removed.decor().suffix()]
                    .into_iter()
                    .flatten()
                    .filter_map(|text| text.as_str())
                    .filter(|text| text.contains('#'))
                    .collect();
                if !comments.is_empty() {
                    if let Some(next) = patterns.get_mut(position) {
                        let prefix = next
                            .decor()
                            .prefix()
                            .and_then(|text| text.as_str())
                            .unwrap_or_default();
                        let prefix = format!("\n{comments}\n{prefix}");
                        next.decor_mut().set_prefix(prefix);
                    } else {
                        let trailing = format!(
                            "\n{comments}\n{}",
                            patterns.trailing().as_str().unwrap_or_default()
                        );
                        patterns.set_trailing(trailing);
                    }
                }
            }
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| ConfigError::SaveError(e.to_string()))?;
    }
    fs::write(path, document.to_string()).map_err(|e| ConfigError::SaveError(e.to_string()))
}

fn create_default_config() -> Config {
    Config {
        browsers: vec![
            BrowserConfig {
                label: "_Firefox".to_string(),
                command: "firefox".to_string(),
                icon_name: "firefox".to_string(),
                patterns: None,
            },
            BrowserConfig {
                label: "_Chrome".to_string(),
                command: "google-chrome".to_string(),
                icon_name: "google-chrome".to_string(),
                patterns: None,
            },
        ],
        default_browser: None,
    }
}

fn validate_config(config: &Config) -> Result<(), ConfigError> {
    if config.browsers.is_empty() {
        return Err(ConfigError::ValidationError(
            "No browsers configured".to_string(),
        ));
    }

    for browser in &config.browsers {
        if browser.label.trim().is_empty() {
            return Err(ConfigError::ValidationError(
                "Browser label cannot be empty".to_string(),
            ));
        }
        if browser.command.trim().is_empty() {
            return Err(ConfigError::ValidationError(
                "Browser command cannot be empty".to_string(),
            ));
        }
    }

    // Validate default browser if specified
    if let Some(ref default_label) = config.default_browser {
        let default_exists = config.browsers.iter().any(|b| b.label == *default_label);
        if !default_exists {
            return Err(ConfigError::ValidationError(format!(
                "Default browser '{}' not found in browsers list",
                default_label
            )));
        }
    }

    Ok(())
}

// Find the first browser that matches the given URL based on configured patterns
// If no pattern matches and a default browser is configured, return the default browser
pub fn find_browser_for_url(url: &str, config: &Config) -> Option<BrowserConfig> {
    // First, try to find a browser with matching patterns
    let pattern_match = config
        .browsers
        .iter()
        .find(|b| {
            b.patterns.as_ref().map_or(false, |pats| {
                pats.iter().any(|pat| {
                    RegexBuilder::new(pat)
                        .case_insensitive(true)
                        .build()
                        .map_or(false, |re| re.is_match(url))
                })
            })
        })
        .cloned();

    // If a pattern matched, return that browser
    if pattern_match.is_some() {
        return pattern_match;
    }

    // If no pattern matched, try to return the default browser
    if let Some(ref default_label) = config.default_browser {
        return config
            .browsers
            .iter()
            .find(|b| b.label == *default_label)
            .cloned();
    }

    // No pattern match and no default browser configured
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::RegexBuilder;

    #[test]
    fn domain_rules_follow_the_existing_pattern_style() {
        let pattern = domain_pattern("https://example.com/start?q=1").unwrap();
        assert_eq!(pattern, r"https?://example\.com(/.*)?");
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .build()
            .unwrap();
        for url in [
            "https://example.com",
            "http://EXAMPLE.COM/other",
            "https://example.com:8443/path",
            "https://example.com?query=1",
            "https://example.com#fragment",
        ] {
            assert!(regex.is_match(url), "Should match {url}");
        }
        for url in [
            "https://sub.example.com/path",
            "https://exampleXcom/path",
            "https://user:password@example.com/path",
            "https://evil.org/example.com",
            "ftp://example.com/path",
        ] {
            assert!(!regex.is_match(url), "Should not match {url}");
        }
        // These patterns intentionally use the same prefix matching as manual rules.
        assert!(regex.is_match("https://example.com.evil.org/path"));
    }

    #[test]
    fn domain_rules_handle_ip_addresses_and_reject_non_web_urls() {
        assert_eq!(
            domain_pattern("https://sqc-prod-us.datadoghq.com/path").unwrap(),
            r"https?://sqc-prod-us\.datadoghq\.com(/.*)?"
        );
        for url in ["http://127.0.0.1/path", "http://[::1]:8080/path"] {
            let pattern = domain_pattern(url).unwrap();
            assert!(regex::Regex::new(&pattern).unwrap().is_match(url));
        }
        for url in [
            "not a URL",
            "file:///tmp/file.html",
            "mailto:user@example.com",
        ] {
            assert!(domain_pattern(url).is_none());
        }
    }

    #[test]
    fn saved_rules_preserve_existing_config_and_route_future_urls() {
        let directory = std::env::temp_dir().join(format!(
            "highbrow-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = directory.join("config/highbrow.toml");
        let mut config = create_default_config();
        let existing_pattern = r"^https://existing\.com/".to_string();
        config.browsers[1].patterns = Some(vec![existing_pattern.clone()]);
        let browser = &config.browsers[1];
        let pattern = domain_pattern("https://example.com/first").unwrap();

        // With no file, save the configured defaults and the new rule.
        save_domain_rule(&path, &config, browser, &pattern).unwrap();
        let source = fs::read_to_string(&path).unwrap();
        let source = format!("# Keep this comment\ncustom = 'keep me'\n{source}")
            .replace(
                "patterns = [",
                "patterns = [\n    # Keep this pattern comment\n    ",
            )
            .replace("\n]", "\n    # Keep this trailing comment\n]");
        fs::write(&path, &source).unwrap();

        // Saving again must preserve comments, unknown fields, and avoid duplicates.
        save_domain_rule(&path, &config, browser, &pattern).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.starts_with("# Keep this comment\ncustom = 'keep me'\n"));
        assert!(saved.contains("# Keep this pattern comment"));
        assert!(saved.contains("# Keep this trailing comment"));
        let document = saved.parse::<toml_edit::DocumentMut>().unwrap();
        let patterns = document["browsers"]
            .as_array_of_tables()
            .unwrap()
            .get(1)
            .unwrap()["patterns"]
            .as_array()
            .unwrap();
        for value in patterns.iter() {
            assert!(
                value
                    .decor()
                    .prefix()
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .contains('\n')
            );
        }
        assert!(patterns.trailing().as_str().unwrap().ends_with('\n'));
        assert!(patterns.trailing_comma());
        let reloaded: Config = toml::from_str(&saved).unwrap();
        assert_eq!(reloaded.browsers.len(), 2);
        assert_eq!(
            reloaded.browsers[1].patterns.as_ref().unwrap(),
            &[existing_pattern, pattern]
        );
        assert_eq!(
            find_browser_for_url("http://example.com/next", &reloaded)
                .unwrap()
                .label,
            browser.label
        );
        assert!(find_browser_for_url("https://other.example.com", &reloaded).is_none());

        let mut changed = config.clone();
        changed.browsers.remove(1);
        let source = toml::to_string_pretty(&changed).unwrap();
        fs::write(&path, &source).unwrap();
        assert!(save_domain_rule(&path, &config, browser, "test").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), source);

        // A malformed existing file must never be replaced with defaults.
        fs::write(&path, "invalid = [").unwrap();
        assert!(save_domain_rule(&path, &config, browser, "test").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "invalid = [");
        fs::remove_file(&path).unwrap();
        fs::remove_dir(path.parent().unwrap()).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn remembering_a_rule_moves_it_from_every_other_browser() {
        let directory = std::env::temp_dir().join(format!(
            "highbrow-reassignment-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("highbrow.toml");
        let config = create_default_config();
        let pattern = domain_pattern("https://example.com/path").unwrap();
        let source = format!(
            r#"# Preserve this comment
[[browsers]]
label = "_Firefox"
command = "firefox"
icon_name = "firefox"
patterns = [
    '{pattern}',
    'https://other\.com(/.*)?', # Preserve this other rule
    '{pattern}',
]

[[browsers]]
label = "_Chrome"
command = "google-chrome"
icon_name = "google-chrome"
patterns = ['{pattern}']

[[browsers]]
label = "Third browser"
command = "third-browser"
icon_name = "third-browser"
patterns = ['{pattern}']

[[browsers]]
label = "No patterns"
command = "fourth-browser"
icon_name = "fourth-browser"
"#
        );
        fs::write(&path, source).unwrap();

        // Read the latest file, including browsers missing from the UI's snapshot.
        save_domain_rule(&path, &config, &config.browsers[1], &pattern).unwrap();
        save_domain_rule(&path, &config, &config.browsers[1], &pattern).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("# Preserve this comment"));
        assert!(saved.contains("# Preserve this other rule"));
        let reloaded: Config = toml::from_str(&saved).unwrap();
        assert_eq!(
            reloaded.browsers[0].patterns.as_ref().unwrap(),
            &[r"https://other\.com(/.*)?"]
        );
        assert_eq!(
            reloaded.browsers[1].patterns.as_ref().unwrap(),
            std::slice::from_ref(&pattern)
        );
        assert!(reloaded.browsers[2].patterns.as_ref().unwrap().is_empty());
        assert!(reloaded.browsers[3].patterns.is_none());
        assert_eq!(
            find_browser_for_url("https://example.com/path", &reloaded)
                .unwrap()
                .label,
            "_Chrome"
        );

        // The destination need not have a patterns array yet.
        save_domain_rule(&path, &config, &reloaded.browsers[3], &pattern).unwrap();
        let reloaded: Config = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(reloaded.browsers[1].patterns.as_ref().unwrap().is_empty());
        assert_eq!(reloaded.browsers[3].patterns.as_ref().unwrap(), &[pattern]);
        assert_eq!(
            find_browser_for_url("https://example.com/path", &reloaded)
                .unwrap()
                .label,
            "No patterns"
        );
        fs::remove_file(path).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
