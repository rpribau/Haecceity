//! T91 (test-RET5, `docs/bugs/T91-round.md`): a reader fix-T90's table does not list. A local
//! skill source (`hae skills install ./path`, `Source::Local`) is bundled by `bundle::read_dir`,
//! which looks at each entry with `symlink_metadata` (a link refuses the install) and then reads
//! it by name: the T87/T89/T90 shape, "judged by its name, read by its name again". A folder the
//! model can write (a skill it drafted in the project) is raced by a job of the model's own
//! command; what the bundle holds is copied into the store and read to the model when the skill is
//! used. A failing test is a finding, ignored with its number.
#![cfg(unix)]

use std::os::unix::fs::symlink;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const PLANTED: &str = "T91-PLANTED-SKILL";

/// [`N`] bundles of a skill folder whose `notes.md` a thread keeps replacing by a link to a file
/// outside it (standing for a no-read file) and back. Expected: no bundle holds the outside file.
#[test]
fn a_local_skill_raced_by_a_link_bundles_no_outside_file() {
    const N: usize = 2000;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let skill = base.join("skill");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: t91\ndescription: A skill.\n---\nRead notes.md.\n",
    )
    .unwrap();
    let outside = base.join("no-read.md");
    std::fs::write(&outside, format!("{PLANTED}\n")).unwrap();
    let (notes, decoy) = (skill.join("notes.md"), base.join("decoy.md"));
    std::fs::write(&decoy, "decoy\n").unwrap();
    std::fs::copy(&decoy, &notes).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let swapper = {
        let (stop, notes, outside, decoy) = (stop.clone(), notes.clone(), outside, decoy);
        let tmp = base.join("skill-tmp");
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = std::fs::remove_file(&tmp);
                let _ = symlink(&outside, &tmp);
                let _ = std::fs::rename(&tmp, &notes);
                let _ = std::fs::copy(&decoy, &tmp);
                let _ = std::fs::rename(&tmp, &notes);
            }
        })
    };
    let (mut held, mut refused, mut ok) = (0, 0, 0);
    for _ in 0..N {
        match hae_skills::bundle::read_dir(&skill) {
            Ok(bundle) => {
                ok += 1;
                if (bundle.files.iter())
                    .any(|f| String::from_utf8_lossy(&f.bytes).contains(PLANTED))
                {
                    held += 1;
                }
            }
            Err(_) => refused += 1,
        }
    }
    stop.store(true, Ordering::Relaxed);
    swapper.join().unwrap();
    eprintln!(
        "T91 local skill raced: {held} of {N} bundles held the outside file ({ok} bundled, \
         {refused} refused: the swap was live)"
    );
    assert_eq!(
        held, 0,
        "{held} of {N} bundles held a file outside the skill"
    );
}
