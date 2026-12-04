use std::collections::BTreeMap;

#[derive(Default)]
struct Node {
    children: BTreeMap<String, Node>,
}

/// Render `/`-separated paths as an ASCII tree.
pub fn render<I, S>(paths: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut root = Node::default();
    for p in paths {
        let mut node = &mut root;
        for comp in p.as_ref().split('/').filter(|c| !c.is_empty() && *c != ".") {
            node = node.children.entry(comp.to_string()).or_default();
        }
    }
    let mut out = String::from(".\n");
    walk(&root, "", &mut out);
    out
}

fn walk(node: &Node, prefix: &str, out: &mut String) {
    let len = node.children.len();
    for (i, (name, child)) in node.children.iter().enumerate() {
        let last = i + 1 == len;
        out.push_str(prefix);
        out.push_str(if last { "└── " } else { "├── " });
        out.push_str(name);
        out.push('\n');
        let next = format!("{prefix}{}", if last { "    " } else { "│   " });
        walk(child, &next, out);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn renders() {
        let t = super::render(["src/main.rs", "src/lib.rs", "Cargo.toml"]);
        assert_eq!(
            t,
            ".\n├── Cargo.toml\n└── src\n    ├── lib.rs\n    └── main.rs\n"
        );
    }
}
