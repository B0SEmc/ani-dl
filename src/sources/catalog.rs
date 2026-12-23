//! Every site, reached when it is first needed.

use super::{AnimeResult, Site, Source};
use anyhow::Result;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

type Connect = Box<dyn Fn() -> Result<Arc<dyn Source>> + Send + Sync>;

struct Slot {
    connect: Connect,
    source: Mutex<Option<Arc<dyn Source>>>,
}

pub struct Catalog {
    voir_anime: Slot,
    anime_sama: Slot,
}

impl Catalog {
    pub fn new(
        voir_anime: impl Fn() -> Result<Arc<dyn Source>> + Send + Sync + 'static,
        anime_sama: impl Fn() -> Result<Arc<dyn Source>> + Send + Sync + 'static,
    ) -> Self {
        let slot = |connect: Connect| Slot {
            connect,
            source: Mutex::default(),
        };
        Self {
            voir_anime: slot(Box::new(voir_anime)),
            anime_sama: slot(Box::new(anime_sama)),
        }
    }

    /// A failed connection is tried again the next time.
    pub fn site(&self, site: Site) -> Result<Arc<dyn Source>> {
        let slot = match site {
            Site::VoirAnime => &self.voir_anime,
            Site::AnimeSama => &self.anime_sama,
        };
        let mut source = slot.source.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(source) = &*source {
            return Ok(source.clone());
        }
        let connected = (slot.connect)()?;
        *source = Some(connected.clone());
        Ok(connected)
    }

    /// Ask the same thing to every site at once.
    pub fn ask_all<T: Send>(
        &self,
        question: impl Fn(&dyn Source) -> Result<T> + Sync,
    ) -> Vec<(Site, Result<T>)> {
        let question = &question;
        thread::scope(|scope| {
            let jobs = Site::ALL.map(|site| {
                let job = scope.spawn(move || question(&*self.site(site)?));
                (site, job)
            });
            jobs.into_iter()
                .map(|(site, job)| {
                    let failed = |_| Err(anyhow::anyhow!("Erreur interne d'ani-dl"));
                    (site, job.join().unwrap_or_else(failed))
                })
                .collect()
        })
    }

    /// Results of every site. Fails only when no site answers.
    pub fn search(&self, query: &str) -> Result<Vec<AnimeResult>> {
        let (mut found, mut failure) = (None, None);
        for (_, result) in self.ask_all(|source| source.search(query)) {
            match result {
                Ok(animes) => found.get_or_insert_with(Vec::new).extend(animes),
                Err(e) => failure = Some(e),
            }
        }
        match (found, failure) {
            (None, Some(e)) => Err(e),
            (found, _) => Ok(found.unwrap_or_default()),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::sources::{Episode, LangProbe, SeasonInfo};
    use anyhow::anyhow;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Gives the same results to every search.
    struct Fake(Vec<AnimeResult>);

    impl Source for Fake {
        fn search(&self, _: &str) -> Result<Vec<AnimeResult>> {
            Ok(self.0.clone())
        }
        fn get_seasons(&self, _: &AnimeResult) -> Result<Vec<SeasonInfo>> {
            unreachable!()
        }
        fn probe_langs(&self, _: &AnimeResult, _: &SeasonInfo) -> Result<LangProbe> {
            unreachable!()
        }
        fn get_episodes(&self, _: &AnimeResult, _: &str, _: &str) -> Result<Vec<Episode>> {
            unreachable!()
        }
        fn page(&self, _: &AnimeResult, _: Option<(&str, &str)>) -> String {
            unreachable!()
        }
    }

    pub fn anime(slug: &str, name: &str) -> AnimeResult {
        AnimeResult {
            name: name.into(),
            slug: slug.into(),
        }
    }

    /// Two sites with these results; `None` for a site that refuses.
    pub fn catalog(voir: Option<Vec<AnimeResult>>, sama: Option<Vec<AnimeResult>>) -> Catalog {
        let site = |results: Option<Vec<AnimeResult>>| {
            move || match results.clone() {
                Some(results) => Ok(Arc::new(Fake(results)) as Arc<dyn Source>),
                None => Err(anyhow!("403")),
            }
        };
        Catalog::new(site(voir), site(sama))
    }

    #[test]
    fn a_search_survives_a_dead_site() {
        let (a, b) = (anime("voiranime:a", "A"), anime("b", "B"));
        let search = |voir, sama| catalog(voir, sama).search("x");
        let both = search(Some(vec![a.clone()]), Some(vec![b.clone()]));
        assert_eq!(both.unwrap(), [a, b.clone()]);
        assert_eq!(search(None, Some(vec![b.clone()])).unwrap(), [b]);
        assert_eq!(search(Some(vec![]), None).unwrap(), []);
        assert!(search(None, None).is_err());
    }

    #[test]
    fn a_site_is_reached_once_but_a_failure_is_not_final() {
        static TRIES: AtomicU32 = AtomicU32::new(0);
        let connect = || match TRIES.fetch_add(1, Ordering::Relaxed) {
            0 => Err(anyhow!("panne")),
            _ => Ok(Arc::new(Fake(vec![])) as Arc<dyn Source>),
        };
        let catalog = Catalog::new(connect, || Err(anyhow!("inutile")));
        assert!(catalog.site(Site::VoirAnime).is_err());
        assert!(catalog.site(Site::VoirAnime).is_ok());
        assert!(catalog.site(Site::VoirAnime).is_ok());
        assert_eq!(TRIES.load(Ordering::Relaxed), 2);
    }
}
