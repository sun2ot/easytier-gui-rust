use std::collections::HashMap;

pub struct I18n {
    pub language: String,
    cn: HashMap<String, String>,
    en: HashMap<String, String>,
}

impl I18n {
    pub fn new(language: String) -> Self {
        Self {
            language,
            cn: parse(include_str!("../upstream/easytier-web/frontend-lib/src/locales/cn.yaml")),
            en: parse(include_str!("../upstream/easytier-web/frontend-lib/src/locales/en.yaml")),
        }
    }

    pub fn t(&self, key: &str) -> String {
        let map = if self.language == "cn" { &self.cn } else { &self.en };
        map.get(key).or_else(|| self.en.get(key)).cloned().unwrap_or_else(|| key.into())
    }

    pub fn text(&self, cn: &str, en: &str) -> String {
        if self.language == "cn" { cn.into() } else { en.into() }
    }
}

fn parse(raw: &str) -> HashMap<String, String> {
    fn flatten(value: &serde_yaml::Value, prefix: &str, result: &mut HashMap<String, String>) {
        match value {
            serde_yaml::Value::Mapping(map) => {
                for (key, value) in map {
                    if let Some(key) = key.as_str() {
                        let next = if prefix.is_empty() { key.into() } else { format!("{prefix}.{key}") };
                        flatten(value, &next, result);
                    }
                }
            }
            serde_yaml::Value::String(text) => { result.insert(prefix.into(), text.clone()); }
            _ => {}
        }
    }
    let value = serde_yaml::from_str(raw).expect("Bundled upstream translations must be valid YAML");
    let mut result = HashMap::new();
    flatten(&value, "", &mut result);
    result
}
