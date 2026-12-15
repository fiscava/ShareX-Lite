//! The file types and start folders the C# app gives its open-file pickers (`FilePickerOpenOptions.FileTypeFilter`,
//! `SuggestedStartLocation`), in one place so the windows that share a list do not each carry a copy of it (#1047).
//! The shared image types and the folder helpers are in `sharex_ui::open_dialog`.

use sharex_l10n::{main as m, screen_capture as sc, tr};
use sharex_ui::open_dialog::all_files;
use sharex_ui::save_dialog::FileType;
use std::path::{Path, PathBuf};

/// The backup to import (`*.sxb`).
pub(crate) fn backup_types() -> Vec<FileType> {
    vec![FileType::new(tr(m::ApplicationSettingsWindow_ShareXBackup), &["sxb"])]
}

/// The custom uploaders to import (`*.sxcu`).
pub(crate) fn custom_uploader_types() -> Vec<FileType> {
    vec![FileType::new(tr(m::CustomUploaderSettingsWindow_CustomUploaderFileType), &["sxcu"])]
}

/// The FFmpeg executable (`*.exe`).
pub(crate) fn ffmpeg_types() -> Vec<FileType> {
    // The Windows binary is `ffmpeg.exe`; elsewhere it has no extension, so every file is offered.
    if cfg!(windows) {
        vec![FileType::new(tr(sc::FFmpegOptionsWindow_FFmpeg_executable), &["exe"])]
    } else {
        every_file_types()
    }
}

/// A custom sound (`PickFileAsync(ChooseAudioFile, WaveAudio, "*.wav")`).
pub(crate) fn wave_types() -> Vec<FileType> {
    vec![FileType::new(tr(m::TaskSettingsWindow_WaveAudio), &["wav"])]
}

/// Every file (`FilePickerFileTypes.All`), as a list.
pub(crate) fn every_file_types() -> Vec<FileType> {
    vec![all_files()]
}

/// The FFmpeg picker's start folder (`FFmpegOptionsWindow`): the folder of the resolved FFmpeg path
/// (`Options.FFmpeg.FFmpegPath`) when that exists, else the Program Files folder (`program_files`, which only Windows
/// has) when that exists.
pub(crate) fn ffmpeg_start_folder(ffmpeg_path: impl AsRef<Path>, program_files: Option<&Path>) -> Option<PathBuf> {
    sharex_ui::open_dialog::folder_of(ffmpeg_path).or_else(|| program_files.and_then(sharex_ui::open_dialog::existing_folder))
}

/// `Environment.GetFolderPath(SpecialFolder.ProgramFiles)`: the `ProgramFiles` folder Windows sets, none elsewhere.
pub(crate) fn program_files_folder() -> Option<PathBuf> {
    std::env::var_os("ProgramFiles").map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(types: &[FileType], index: usize) -> String {
        types[index].pattern()
    }

    #[test]
    fn the_single_format_pickers_list_only_their_format() {
        assert_eq!(pattern(&backup_types(), 0), "*.sxb");
        assert_eq!(backup_types().len(), 1);
        assert_eq!(pattern(&custom_uploader_types(), 0), "*.sxcu");
        // The ffmpeg binary is `ffmpeg.exe` on Windows; elsewhere it has no extension, so every file is offered.
        if cfg!(windows) {
            assert_eq!(pattern(&ffmpeg_types(), 0), "*.exe");
        } else {
            assert_eq!(ffmpeg_types(), every_file_types());
        }
        assert_eq!(pattern(&wave_types(), 0), "*.wav");
        assert_eq!(every_file_types(), vec![all_files()]);
    }

    #[test]
    fn ffmpeg_starts_in_its_folder_else_program_files() {
        let here = std::env::temp_dir();
        let other = here.join("sharex-app-no-such-program-files");
        let ffmpeg = here.join("ffmpeg.exe");
        // The resolved FFmpeg path's folder wins over Program Files.
        assert_eq!(ffmpeg_start_folder(&ffmpeg, Some(&here)), Some(here.clone()));
        // A path in a folder that is gone, bare binary name ("ffmpeg"/"ffmpeg.exe"), or empty path falls back to
        // Program Files when it exists.
        let gone = other.join("ffmpeg.exe");
        assert_eq!(ffmpeg_start_folder(&gone, Some(&here)), Some(here.clone()));
        assert_eq!(ffmpeg_start_folder("", Some(&here)), Some(here.clone()));
        assert_eq!(ffmpeg_start_folder(PathBuf::from("ffmpeg"), Some(&here)), Some(here.clone()));
        assert_eq!(ffmpeg_start_folder("ffmpeg.exe", Some(&here)), Some(here.clone()));
        // Neither exists (Linux and macOS have no Program Files): the system chooses.
        assert_eq!(ffmpeg_start_folder(&gone, Some(&other)), None);
        assert_eq!(ffmpeg_start_folder(PathBuf::from("ffmpeg"), None), None);
        assert_eq!(ffmpeg_start_folder("", None), None);
    }
}
