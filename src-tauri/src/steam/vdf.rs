//! Low-level parsing of Valve's VDF/keyvalues text format.
//!
//! Steam describes its library locations (`libraryfolders.vdf`) and each
//! installed game (`appmanifest_*.acf`) using the same simple nested
//! key-value tree format. Rather than hand-rolling a parser for it, this
//! module wraps the `keyvalues-parser` crate — part of the actively
//! maintained `vdf-rs` project (<https://codeberg.org/CosmicHarper/vdf-rs>)
//! purpose-built for reading/writing this exact Steam file format.

use std::path::PathBuf;

use keyvalues_parser::Obj;

/// The fields extracted from a single `appmanifest_*.acf` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppManifest {
    pub appid: String,
    pub name: String,
    pub installdir: String,
}

/// Parses a `libraryfolders.vdf` document and returns every library's
/// `path` entry.
///
/// The file has roughly this shape (Steam always writes at least one entry,
/// numbered from `"0"`, for its own default library):
///
/// ```text
/// "libraryfolders"
/// {
///     "0"
///     {
///         "path"      "C:\\Program Files (x86)\\Steam"
///         "apps"
///         {
///             "440"   "1234567"
///         }
///     }
///     "1"
///     {
///         "path"      "D:\\SteamLibrary"
///     }
/// }
/// ```
pub fn parse_library_folders(text: &str) -> Result<Vec<PathBuf>, String> {
    let parsed =
        keyvalues_parser::parse(text).map_err(|err| format!("invalid VDF syntax: {err}"))?;
    let root_obj = parsed
        .value
        .get_obj()
        .ok_or_else(|| "root value is not an object".to_string())?;

    let mut paths = Vec::new();
    for (_key, values) in root_obj.iter() {
        for value in values {
            let Some(entry_obj) = value.get_obj() else {
                continue;
            };
            if let Some(path) = get_str_ci(entry_obj, "path") {
                paths.push(PathBuf::from(path));
            }
        }
    }
    Ok(paths)
}

/// Parses a single `appmanifest_*.acf` file, extracting the fields needed
/// to identify the game and locate its install directory.
pub fn parse_app_manifest(text: &str) -> Result<AppManifest, String> {
    let parsed =
        keyvalues_parser::parse(text).map_err(|err| format!("invalid VDF syntax: {err}"))?;
    let obj = parsed
        .value
        .get_obj()
        .ok_or_else(|| "root value is not an object".to_string())?;

    let appid = get_str_ci(obj, "appid")
        .ok_or_else(|| "missing 'appid' field".to_string())?
        .to_string();
    let name = get_str_ci(obj, "name")
        .ok_or_else(|| "missing 'name' field".to_string())?
        .to_string();
    let installdir = get_str_ci(obj, "installdir")
        .ok_or_else(|| "missing 'installdir' field".to_string())?
        .to_string();

    Ok(AppManifest {
        appid,
        name,
        installdir,
    })
}

/// Case-insensitive lookup of the first string value directly under `obj`.
///
/// Valve isn't perfectly consistent about key casing across its VDF files,
/// so lookups here tolerate that rather than requiring an exact match.
fn get_str_ci<'a>(obj: &'a Obj<'_>, key: &str) -> Option<&'a str> {
    obj.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, values)| values.first())
        .and_then(|value| value.get_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIBRARY_FOLDERS_FIXTURE: &str = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"contentid"		"1234567890"
		"totalsize"		"0"
		"apps"
		{
			"440"		"1234567"
		}
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
		"label"		""
		"contentid"		"9876543210"
		"totalsize"		"0"
		"apps"
		{
			"570"		"7654321"
		}
	}
}
"#;

    const APP_MANIFEST_440_FIXTURE: &str = r#"
"AppState"
{
	"appid"		"440"
	"Universe"		"1"
	"name"		"Team Fortress 2"
	"StateFlags"		"4"
	"installdir"		"Team Fortress 2"
	"LastUpdated"		"1700000000"
}
"#;

    const MALFORMED_ACF_FIXTURE: &str = r#"
"AppState"
{
	"appid"		"440"
	"name"		"Team Fortress 2"
	this is not valid vdf at all { "
"#;

    #[test]
    fn parses_two_library_paths_from_libraryfolders_vdf() {
        let paths = parse_library_folders(LIBRARY_FOLDERS_FIXTURE).expect("should parse");

        assert_eq!(paths.len(), 2);
        assert!(paths.contains(&PathBuf::from(r"C:\Program Files (x86)\Steam")));
        assert!(paths.contains(&PathBuf::from(r"D:\SteamLibrary")));
    }

    #[test]
    fn parses_appid_name_and_installdir_from_app_manifest() {
        let manifest = parse_app_manifest(APP_MANIFEST_440_FIXTURE).expect("should parse");

        assert_eq!(manifest.appid, "440");
        assert_eq!(manifest.name, "Team Fortress 2");
        assert_eq!(manifest.installdir, "Team Fortress 2");
    }

    #[test]
    fn malformed_app_manifest_returns_err_instead_of_panicking() {
        let result = parse_app_manifest(MALFORMED_ACF_FIXTURE);
        assert!(result.is_err());
    }

    #[test]
    fn app_manifest_missing_required_field_returns_err() {
        let text = r#"
"AppState"
{
	"appid"		"440"
	"name"		"Team Fortress 2"
}
"#;
        let result = parse_app_manifest(text);
        assert!(result.is_err());
    }

    #[test]
    fn empty_library_folders_returns_empty_list() {
        let text = r#"
"libraryfolders"
{
}
"#;
        let paths = parse_library_folders(text).expect("should parse");
        assert!(paths.is_empty());
    }
}
