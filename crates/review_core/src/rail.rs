#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Focus,
    Need,
    User,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Segment {
    pub above: Option<Role>,
    pub below: Option<Role>,
    pub node: Option<Role>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Links {
    needs: Vec<Vec<(usize, String)>>,
    users: Vec<Vec<usize>>,
}

impl Links {
    pub fn new(mut needs: Vec<Vec<(usize, String)>>) -> Links {
        let mut users = vec![Vec::new(); needs.len()];
        for (at, needs) in needs.iter_mut().enumerate() {
            needs.retain(|(need, _)| *need < at);
            needs.sort_by_key(|(need, _)| *need);
            needs.dedup_by_key(|(need, _)| *need);
            for (need, _) in needs {
                users[*need].push(at);
            }
        }
        Links { needs, users }
    }

    pub fn is_empty(&self) -> bool {
        self.needs.iter().all(Vec::is_empty)
    }

    pub fn needs(&self, at: usize) -> &[(usize, String)] {
        self.needs.get(at).map_or(&[], Vec::as_slice)
    }

    pub fn users(&self, at: usize) -> &[usize] {
        self.users.get(at).map_or(&[], Vec::as_slice)
    }

    pub fn role(&self, focus: usize, at: usize) -> Option<Role> {
        let (needs, users) = (self.needs(focus), self.users(focus));
        if needs.is_empty() && users.is_empty() {
            None
        } else if at == focus {
            Some(Role::Focus)
        } else if needs.iter().any(|(need, _)| *need == at) {
            Some(Role::Need)
        } else if users.contains(&at) {
            Some(Role::User)
        } else {
            None
        }
    }

    pub fn header(&self, focus: usize, at: usize) -> Segment {
        Segment {
            above: at
                .checked_sub(1)
                .and_then(|before| self.under(focus, before)),
            below: self.under(focus, at),
            node: self.role(focus, at),
        }
    }

    pub fn under(&self, focus: usize, at: usize) -> Option<Role> {
        let first = self.needs(focus).first().map_or(focus, |(need, _)| *need);
        let last = self.users(focus).last().copied().unwrap_or(focus);
        if (first..focus).contains(&at) {
            Some(Role::Need)
        } else if (focus..last).contains(&at) {
            Some(Role::User)
        } else {
            None
        }
    }
}
