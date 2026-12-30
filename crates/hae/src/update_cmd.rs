//! `hae update` (docs/design/UPDATE.md §5.1, §8): the person's one act. The engine decides the version (U10).

use std::process::ExitCode;

use anyhow::Result;
use hae_host::update::{LINES, Refused, Updates};

pub(crate) async fn run(check: bool) -> Result<ExitCode> {
    // Also behind a global option, where the table of verbs does not find it (`hae --model x update`).
    crate::knowledge_cmd::refuse_under_session("update")?;
    let state = hae_config::state_dir().unwrap_or_default();
    // The person asks: `update.check` is about the question Haecceity asks by itself.
    let Some(updates) = Updates::here(&state, true) else {
        eprintln!(
            "This hae was built from source, so it does not update itself. Build the new version the way you built \
             this one."
        );
        return Ok(ExitCode::FAILURE);
    };
    let done = if check {
        match updates.check_now().await {
            Ok(Some(version)) => {
                println!("{}", updates.out(&version));
                Ok(true)
            }
            Ok(None) => Ok(match updates.app_behind().await {
                Some(app) => {
                    eprintln!("{}. To finish: hae update", left_behind(&updates, &app));
                    false
                }
                None => up_to_date(&updates),
            }),
            Err(why) => Err(why),
        }
    } else {
        update(&updates).await
    };
    let done = done.unwrap_or_else(|why| refused(&updates, why));
    // T140-002: whatever stopped it, a desktop app left behind is named, with the way out that needs no `hae`.
    if !done
        && !check
        && let Some(app) = updates.app_behind().await
    {
        eprintln!(
            "{}. If hae update does not finish it, run the install line:\n  {}",
            left_behind(&updates, &app),
            updates.install_line()
        );
    }
    Ok(ExitCode::from(u8::from(!done)))
}

async fn update(updates: &Updates) -> Result<bool, Refused> {
    let installing = updates.install().await?;
    let finishes = installing.finishes().map(str::to_owned);
    match &finishes {
        Some(app) => println!("{}. Finishing the update.", left_behind(updates, app)),
        None => println!(
            "Updating hae {} to {}.",
            updates.running(),
            installing.version()
        ),
    }
    let mut shown = 0;
    let ended = installing
        .finish(|line| {
            shown += 1;
            if shown <= LINES {
                println!("{line}");
            }
        })
        .await;
    if ended.ok && finishes.is_some() {
        println!(
            "The desktop app is {} now. If it is open, quit it and open it again.",
            ended.version
        );
    } else if ended.ok {
        println!(
            "Updated to {}. Quit hae in your other terminals, and hae serve, and start them again. If the desktop app \
             is open, quit it and open it again.",
            ended.version
        );
    } else {
        match finishes {
            Some(_) => eprintln!("The desktop app was not renewed."),
            None => eprintln!("Not updated: hae is still {}.", updates.running()),
        }
        if shown > LINES {
            // More than was shown above: how it ended is what helps.
            ended.lines.iter().for_each(|line| eprintln!("{line}"));
        }
    }
    Ok(ended.ok)
}

pub(crate) fn left_behind(updates: &Updates, app: &str) -> String {
    format!(
        "The desktop app beside hae is {app}, hae is {}",
        updates.running()
    )
}

fn up_to_date(updates: &Updates) -> bool {
    println!("hae {} is the newest version.", updates.running());
    true
}

/// Whether that is a good end.
fn refused(updates: &Updates, why: Refused) -> bool {
    match why {
        Refused::UpToDate => return up_to_date(updates),
        Refused::Restart => {
            eprintln!("hae was already updated. Quit this one and start it again.");
        }
        Refused::Running => {
            eprintln!("Another hae is checking or updating now. Try again in a moment.")
        }
        Refused::CouldNotCheck(why) => eprintln!("Could not check for a new version: {why}."),
        Refused::NoInstaller(version) => eprintln!(
            "Not updated: hae is still {}. The installer of {version} could not be fetched; try again later.",
            updates.running()
        ),
    }
    false
}
