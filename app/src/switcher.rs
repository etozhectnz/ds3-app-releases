//! Decides which profile fits the game that is running now.

use std::collections::{BTreeMap, BTreeSet};

/// Remembers what was in use before a game, to bring it back afterwards.
#[derive(Default)]
pub struct Switcher {
    /// Games from the list that were running last time.
    running: BTreeSet<String>,
    current: Option<Current>,
}

struct Current {
    game: String,
    /// The profile chosen for the game.
    profile: u32,
    /// The profile to return to.
    before: u32,
}

impl Switcher {
    pub fn in_game(&self) -> bool {
        self.current.is_some()
    }

    /// `programs` are the running programs and `games` the list of the user,
    /// both in lower case. Returns the profile to switch to. A profile chosen
    /// by hand during a game stays until another game starts.
    pub fn update(
        &mut self,
        programs: &BTreeSet<String>,
        games: &BTreeMap<String, u32>,
        active: u32,
    ) -> Option<u32> {
        let running: BTreeSet<String> = games
            .keys()
            .filter(|game| programs.contains(*game))
            .cloned()
            .collect();
        let started = running.difference(&self.running).next().cloned();
        let same = self
            .current
            .as_ref()
            .map(|current| &current.game)
            .filter(|game| running.contains(*game))
            .cloned();
        let game = started.or(same).or_else(|| running.first().cloned());
        self.running = running;

        let last = self.current.take();
        let Some(game) = game else {
            return last
                .filter(|last| last.profile == active)
                .map(|last| last.before);
        };
        let profile = games[&game];
        if last
            .as_ref()
            .is_some_and(|last| last.game == game && last.profile == profile)
        {
            self.current = last;
            return None;
        }
        let before = match last {
            Some(last) if last.profile == active => last.before,
            _ => active,
        };
        self.current = Some(Current {
            game,
            profile,
            before,
        });
        Some(profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: u32 = 1;
    const RACING: u32 = 2;
    const GTA: u32 = 3;

    /// Follows the switcher the way the app does.
    struct World {
        switcher: Switcher,
        games: BTreeMap<String, u32>,
        active: u32,
    }

    impl World {
        fn new() -> Self {
            let games = [("acs.exe", RACING), ("gta_sa.exe", GTA)];
            Self {
                switcher: Switcher::default(),
                games: games.map(|(game, id)| (game.to_owned(), id)).into(),
                active: DESKTOP,
            }
        }

        fn run(&mut self, programs: &[&str]) -> u32 {
            let programs = programs.iter().map(|name| (*name).to_owned()).collect();
            if let Some(id) = self.switcher.update(&programs, &self.games, self.active) {
                self.active = id;
            }
            self.active
        }
    }

    #[test]
    fn a_game_brings_its_profile_and_gives_the_old_one_back() {
        let mut world = World::new();
        assert_eq!(world.run(&["explorer.exe"]), DESKTOP);
        assert_eq!(world.run(&["explorer.exe", "acs.exe"]), RACING);
        assert!(world.switcher.in_game());
        assert_eq!(world.run(&["acs.exe"]), RACING);
        assert_eq!(world.run(&["explorer.exe"]), DESKTOP);
        assert!(!world.switcher.in_game());
    }

    #[test]
    fn a_choice_by_hand_during_a_game_stays() {
        let mut world = World::new();
        world.run(&["acs.exe"]);
        world.active = GTA;
        assert_eq!(world.run(&["acs.exe"]), GTA);
        assert_eq!(world.run(&[]), GTA);
    }

    #[test]
    fn the_game_started_last_wins() {
        let mut world = World::new();
        world.run(&["gta_sa.exe"]);
        assert_eq!(world.run(&["acs.exe", "gta_sa.exe"]), RACING);
        assert_eq!(world.run(&["gta_sa.exe"]), GTA);
        assert_eq!(world.run(&[]), DESKTOP);
    }

    #[test]
    fn changes_to_the_list_work_while_the_game_runs() {
        let mut world = World::new();
        world.games.remove("acs.exe");
        assert_eq!(world.run(&["acs.exe"]), DESKTOP);
        world.games.insert("acs.exe".into(), RACING);
        assert_eq!(world.run(&["acs.exe"]), RACING);
        world.games.insert("acs.exe".into(), GTA);
        assert_eq!(world.run(&["acs.exe"]), GTA);
        world.games.remove("acs.exe");
        assert_eq!(world.run(&["acs.exe"]), DESKTOP);
    }
}
