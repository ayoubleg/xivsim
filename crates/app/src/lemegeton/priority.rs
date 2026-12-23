//! Priority is evaluated once, when a mechanic has revealed all its targets.
use super::config::{ModuleConfig, JOBS, ROLES};
use std::f64::consts::PI;

#[derive(Clone, Debug)]
pub struct Party {
    pub order: [usize; 8],
    pub names: [String; 8],
    pub jobs: [u32; 8],
    pub pos: [[f64; 2]; 8],
    pub viewer: usize,
}

impl Default for Party {
    fn default() -> Self {
        Self {
            order: [0, 1, 2, 3, 4, 5, 6, 7],
            names: Default::default(),
            jobs: [0; 8],
            pos: [[0.; 2]; 8],
            viewer: 0,
        }
    }
}

impl Party {
    pub fn role(&self, i: usize) -> usize {
        match self.jobs[i] {
            19 | 21 | 32 | 37 => 0,
            24 | 28 | 33 | 40 => 1,
            20 | 22 | 30 | 34 | 39 | 41 => 2,
            23 | 31 | 38 => 3,
            0 => [0, 0, 1, 1, 2, 2, 3, 4][i],
            _ => 4,
        }
    }

    pub fn members(&self, mask: u8) -> Vec<usize> {
        self.order.into_iter().filter(|i| mask & (1 << i) != 0).collect()
    }

    pub fn sorted(&self, mask: u8, m: &ModuleConfig) -> Vec<usize> {
        let mut actors = self.members(mask);
        let prio = m.priority.as_str();
        match prio {
            "Clockspots" => return self.clockspots(actors, m.start, m.reverse),
            "CongaX" | "CongaY" => {
                let axis = usize::from(prio == "CongaY");
                actors.sort_by(|&a, &b| self.pos[a][axis].total_cmp(&self.pos[b][axis]));
            }
            "Alphabetic" => actors.sort_by_cached_key(|&i| self.names[i].to_lowercase()),
            "Role" | "Trinity" | "Player" | "Job" | "PartyListCustom" => {
                let order = m.order();
                actors.sort_by_cached_key(|&i| {
                    let name = match prio {
                        "Role" => ROLES[self.role(i)].to_string(),
                        "Trinity" => ["Tank", "Healer", "DPS"][self.role(i).min(2)].to_string(),
                        "Job" => JOBS.iter().find(|(_, id)| *id == self.jobs[i]).map_or("", |x| x.0).to_string(),
                        "PartyListCustom" => (1 + self.order.iter().position(|&s| s == i).unwrap_or(i)).to_string(),
                        _ => self.names[i].clone(),
                    };
                    order.iter().position(|x| *x == name).unwrap_or(0)
                });
                return actors;
            }
            _ => {}
        }
        if m.reverse {
            actors.reverse();
        }
        actors
    }

    // Follow Core/AutomarkerPrio's west-first sector selection, including its
    // fill rule when two actors line up in the same sector.
    fn clockspots(&self, actors: Vec<usize>, start: usize, reverse: bool) -> Vec<usize> {
        if actors.len() < 2 {
            return actors;
        }
        let mid = |axis: usize| actors.iter().map(|&i| self.pos[i][axis]).sum::<f64>() / actors.len() as f64;
        let (x, z) = (mid(0), mid(1));
        let angle = |i: usize| (z - self.pos[i][1]).atan2(x - self.pos[i][0]);
        let mut slots = [None; 8];
        for dir in [6, 7, 0, 1, 2, 3, 4, 5] {
            let next = actors
                .iter()
                .copied()
                .filter(|&i| !slots.contains(&Some(i)))
                .filter_map(|i| {
                    let a = angle(i);
                    let score = match dir {
                        6 if a.abs() < PI / 8. => a.abs(),
                        2 if a.abs() >= 7. * PI / 8. => -a.abs(),
                        7 if a > 0. => a,
                        0 if a > PI / 4. => a,
                        1 if a > PI / 2. => a,
                        3 if a > -PI => a,
                        4 if a > -3. * PI / 4. => a,
                        5 if a > -PI / 2. => a,
                        _ => return None,
                    };
                    Some((i, score))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            slots[dir] = next.map(|pair| pair.0);
        }
        for i in actors {
            if !slots.contains(&Some(i)) {
                if let Some(empty) = slots.iter_mut().find(|v| v.is_none()) {
                    *empty = Some(i);
                }
            }
        }
        (0..8)
            .filter_map(|i| slots[(start % 8 + if reverse { 8 - i } else { i }) % 8])
            .collect()
    }
}
