//! Writes the files of the app into a folder, as the server has them: `page DIR`. The page checks serve them from
//! there, see `tools/page.sh`.

use std::{env, fs, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let Some(folder) = env::args_os().nth(1) else {
        eprintln!("page DIR writes the files of the page into DIR, which has to be new or empty");
        return ExitCode::FAILURE;
    };
    match write(Path::new(&folder)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(what) => {
            eprintln!("page: {what}");
            ExitCode::FAILURE
        }
    }
}

/// Only into an empty folder, so that nothing of an older version stays between them.
fn write(folder: &Path) -> Result<(), String> {
    let said = |error| format!("{}: {error}", folder.display());
    fs::create_dir_all(folder).map_err(said)?;
    if fs::read_dir(folder).map_err(said)?.next().is_some() {
        return Err(format!("{} is not empty", folder.display()));
    }
    for (name, bytes) in cq_web::files() {
        fs::write(folder.join(name), bytes).map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_what_the_server_has_and_only_into_an_empty_folder() {
        let folder = env::temp_dir().join(format!("cq-page-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        write(&folder).expect("written");
        for name in ["main.js", "way-back.js", "style.css"] {
            assert_eq!(fs::read(folder.join(name)).expect("there"), cq_web::asset(name).expect("built in").plain);
        }
        let there = fs::read_dir(&folder).expect("the folder").count();
        assert_eq!(there, cq_web::files().len());
        assert!(!folder.join("way-back.ts").exists() && folder.join("index.html").exists());
        let again = write(&folder).expect_err("full");
        assert!(again.ends_with("is not empty"), "{again}");
        fs::remove_dir_all(&folder).expect("gone again");
    }
}
