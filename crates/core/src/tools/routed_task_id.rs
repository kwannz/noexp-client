//! `BackgroundTaskInfo.task_id` values whose suffix names the owner that can cancel them
//! (GOV-004). This is the only place that formats or parses these prefixes in Rust.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutedTaskId<'a> {
    BackgroundCommand(&'a str),
    Terminal(&'a str),
    Fanout(&'a str),
}
impl<'a> RoutedTaskId<'a> {
    fn prefix(self) -> &'static str {
        match self {
            Self::BackgroundCommand(_) => "bgcmd:",
            Self::Terminal(_) => "term:",
            Self::Fanout(_) => "fanout:",
        }
    }
    pub fn owner_id(self) -> &'a str {
        match self {
            Self::BackgroundCommand(id) | Self::Terminal(id) | Self::Fanout(id) => id,
        }
    }
    pub fn task_id(self) -> String {
        format!("{}{}", self.prefix(), self.owner_id())
    }
    pub fn parse(task_id: &'a str) -> Option<Self> {
        let kinds: [fn(&'a str) -> Self; 3] =
            [Self::BackgroundCommand, Self::Terminal, Self::Fanout];
        kinds.into_iter().find_map(|make| {
            task_id
                .strip_prefix(make("").prefix())
                .filter(|id| !id.is_empty())
                .map(make)
        })
    }
}
