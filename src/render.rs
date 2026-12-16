use crate::{
    config::{Color, Module, Theme},
    metrics::{Grade, Snapshot, mspt_grade, ping_grade, tps_grade},
};

/// Style plan, deliberately independent of the WASM host for native testing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub colors: [Color; 2],
}
impl Span {
    fn plain(text: &str, color: Color) -> Self {
        Self {
            text: text.into(),
            colors: [color; 2],
        }
    }
}
pub fn render(values: &Snapshot, modules: &[Module], separator: &str, theme: &Theme) -> Vec<Span> {
    let mut line = Vec::with_capacity(4 * modules.len());
    for (i, module) in modules.iter().enumerate() {
        if i > 0 {
            line.push(Span::plain(separator, theme.text));
        }
        let (name, value, grade) = match module {
            Module::Tps => (
                "TPS",
                format!("{:.2}", values.tps),
                tps_grade(values.tps * 20. / values.target),
            ),
            Module::Mspt => (
                "MSPT",
                format!("{:.2}", values.mspt),
                mspt_grade(values.mspt * values.target / 20.),
            ),
            Module::Ping => (
                "Ping",
                format!("{}ms", values.ping),
                ping_grade(values.ping),
            ),
            Module::Players => (
                "Players",
                if values.max_players == 0 {
                    values.players.to_string()
                } else {
                    format!("{}/{}", values.players, values.max_players)
                },
                Grade::Neutral,
            ),
            Module::Memory => (
                "Host RAM",
                values
                    .host
                    .ram_bytes
                    .map(|(used, total)| format!("{}/{} MiB", used / 1048576, total / 1048576))
                    .unwrap_or_else(|| "N/A".into()),
                Grade::Neutral,
            ),
            Module::Cpu => (
                "Logical CPUs",
                values
                    .host
                    .cpus
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "N/A".into()),
                Grade::Neutral,
            ),
        };
        line.push(Span::plain(name, theme.text));
        line.push(Span::plain(": ", theme.secondary));
        let colors = match grade {
            Grade::Good => theme.good,
            Grade::Medium => theme.medium,
            Grade::Low => theme.low,
            Grade::Neutral => [theme.secondary; 2],
        };
        line.push(Span {
            text: value,
            colors,
        });
    }
    line
}
