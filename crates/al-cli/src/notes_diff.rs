use std::fmt::Write as _;

const MAX_DIFF_CELLS: usize = 1_000_000;

pub fn render(current_name: &str, current: &str, proposed_name: &str, proposed: &str) -> String {
    let mut output = String::new();
    writeln!(output, "--- {current_name}").unwrap();
    writeln!(output, "+++ {proposed_name}").unwrap();
    if current == proposed {
        output.push_str("No changes\n");
        return output;
    }

    let old = current.lines().collect::<Vec<_>>();
    let new = proposed.lines().collect::<Vec<_>>();
    let cells = old
        .len()
        .saturating_add(1)
        .saturating_mul(new.len().saturating_add(1));
    if cells > MAX_DIFF_CELLS {
        output.push_str("# Diff too large; showing full replacement\n");
        append_replacement(&mut output, &old, &new);
    } else {
        append_lcs_diff(&mut output, &old, &new);
    }
    output
}

fn append_replacement(output: &mut String, old: &[&str], new: &[&str]) {
    for line in old {
        writeln!(output, "-{line}").unwrap();
    }
    for line in new {
        writeln!(output, "+{line}").unwrap();
    }
}

fn lcs_table(old: &[&str], new: &[&str], width: usize) -> Vec<usize> {
    let mut table = vec![0; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            let index = i * width + j;
            table[index] = if old[i] == new[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    table
}

struct DiffState<'a> {
    old: &'a [&'a str],
    new: &'a [&'a str],
    table: Vec<usize>,
    width: usize,
    old_index: usize,
    new_index: usize,
}

impl<'a> DiffState<'a> {
    fn new(old: &'a [&'a str], new: &'a [&'a str]) -> Self {
        let width = new.len() + 1;
        Self {
            old,
            new,
            table: lcs_table(old, new, width),
            width,
            old_index: 0,
            new_index: 0,
        }
    }

    fn next(&mut self) -> Option<(char, &'a str)> {
        let before = self.old.get(self.old_index).copied();
        let after = self.new.get(self.new_index).copied();
        if let (Some(line), Some(next)) = (before, after)
            && line == next
        {
            self.old_index += 1;
            self.new_index += 1;
            return Some((' ', line));
        }
        if let Some(line) = before
            && (after.is_none() || self.prefers_removal())
        {
            self.old_index += 1;
            return Some(('-', line));
        }
        after.map(|line| {
            self.new_index += 1;
            ('+', line)
        })
    }

    fn prefers_removal(&self) -> bool {
        let remove_next = self.table[(self.old_index + 1) * self.width + self.new_index];
        let add_next = self.table[self.old_index * self.width + self.new_index + 1];
        remove_next >= add_next
    }
}

fn append_lcs_diff(output: &mut String, old: &[&str], new: &[&str]) {
    let mut state = DiffState::new(old, new);
    while let Some((prefix, line)) = state.next() {
        writeln!(output, "{prefix}{line}").unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::render;

    #[test]
    fn line_diff_keeps_context_around_insertions_and_deletions() {
        let diff = render(
            "old",
            "first\nremoved\nlast\n",
            "new",
            "first\nadded\nlast\n",
        );
        assert_eq!(diff, "--- old\n+++ new\n first\n-removed\n+added\n last\n");
    }

    #[test]
    fn line_diff_handles_an_empty_current_file() {
        assert_eq!(
            render("old", "", "new", "line\n"),
            "--- old\n+++ new\n+line\n"
        );
    }

    #[test]
    fn line_diff_uses_replacement_when_the_lcs_table_would_be_large() {
        let old = (0..1_000)
            .map(|index| format!("old-{index}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new = (0..1_000)
            .map(|index| format!("new-{index}"))
            .collect::<Vec<_>>()
            .join("\n");
        let diff = render("old", &old, "new", &new);
        assert!(diff.contains("Diff too large; showing full replacement"));
        assert!(diff.contains("-old-0"));
        assert!(diff.contains("+new-999"));
    }
}
