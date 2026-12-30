use super::Place;
use std::path::Path;

/// The folders of one folder set: a build folder with a file, its file record, and a target
/// folder with a file.
fn set(root: &Path, mark: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let (build, target) = (root.join("build").join("n0"), root.join("target").join("n0"));
    for folder in [&build, &target] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("mark"), mark).unwrap();
    }
    std::fs::write(build.with_extension("files"), mark).unwrap();
    (build, target)
}

#[test]
fn two_folder_sets_build_at_one_place_and_keep_their_folders() {
    let cache = tempfile::tempdir().unwrap();
    let (shared, marked) = (cache.path().join("shared/a"), cache.path().join("build-code/b"));
    let (shared_build, shared_target) = set(&shared, "shared");
    let (marked_build, marked_target) = set(&marked, "marked");
    let mut places = Vec::new();
    for (build, target, mark) in [(&shared_build, &shared_target, "shared"), (&marked_build, &marked_target, "marked")] {
        let place = Place::take(cache.path(), "n0", build, target).unwrap();
        assert_eq!(std::fs::read_to_string(place.build().join("mark")).unwrap(), mark);
        assert_eq!(std::fs::read_to_string(place.target().join("mark")).unwrap(), mark);
        assert!(!build.exists() && !target.exists());
        places.push((place.build(), place.target()));
        place.end().unwrap();
        assert_eq!(std::fs::read_to_string(target.join("mark")).unwrap(), mark);
        assert_eq!(std::fs::read_to_string(build.with_extension("files")).unwrap(), mark);
    }
    // Each set builds at one same absolute place.
    assert_eq!(places[0], places[1]);
    assert_eq!(places[0].0, cache.path().join("place/n0/build"));
    // Negative: a different name (a level or a configuration) has a different place.
    let other = Place::take(cache.path(), "n0-release", &shared_build, &shared_target).unwrap();
    assert_ne!(other.build(), places[0].0);
}

#[test]
fn a_place_that_a_stopped_process_left_goes_back_to_its_set() {
    let cache = tempfile::tempdir().unwrap();
    let (marked_build, marked_target) = set(&cache.path().join("build-code/b"), "marked");
    let (shared_build, shared_target) = set(&cache.path().join("shared/a"), "shared");
    // A process stops in the build: no drop runs, and the folders of the marked set stay at the
    // place with the owner file.
    let stopped = Place::take(cache.path(), "n0", &marked_build, &marked_target).unwrap();
    let (place_build, place_target) = (stopped.build(), stopped.target());
    stopped.lock.unlock().unwrap();
    std::mem::forget(stopped);
    assert!(place_target.join("mark").is_file() && !marked_target.exists());
    // The next build of a different set gets its own folders, never the folders of the marked set.
    let next = Place::take(cache.path(), "n0", &shared_build, &shared_target).unwrap();
    assert_eq!(std::fs::read_to_string(place_target.join("mark")).unwrap(), "shared");
    assert_eq!(std::fs::read_to_string(place_build.join("mark")).unwrap(), "shared");
    assert_eq!(std::fs::read_to_string(marked_target.join("mark")).unwrap(), "marked");
    assert_eq!(std::fs::read_to_string(marked_build.with_extension("files")).unwrap(), "marked");
    next.end().unwrap();
    // A set with no build yet has no folder: the place starts empty, and the new folders go to
    // the set at the end.
    let fresh = cache.path().join("build-code/c");
    let (fresh_build, fresh_target) = (fresh.join("build/n0"), fresh.join("target/n0"));
    let place = Place::take(cache.path(), "n0", &fresh_build, &fresh_target).unwrap();
    assert!(!place.build().exists() && !place.target().exists());
    std::fs::create_dir_all(place.target()).unwrap();
    place.end().unwrap();
    assert!(fresh_target.is_dir() && !fresh_build.exists());
}
