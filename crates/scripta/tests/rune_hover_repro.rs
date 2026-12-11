use rune::{Cx, El, Env, PillStyle, Runtime, col};
use rune_kit::{InputEdit, InputTransform, Markdown, MarkdownStyle};

#[derive(Default)]
struct App {
    hovered: Vec<Option<String>>,
}

fn view(_: &App, _: &mut Cx<App>) -> El {
    let transform = InputTransform::new(|slice| {
        slice
            .match_indices("[[Target]]")
            .map(|(at, m)| InputEdit::new(at..at + m.len(), "[Target](masscode-note:target)"))
            .collect()
    });
    col().w(420.0).child(
        Markdown::new("See [Direct](masscode-note:direct) and [[Target]].")
            .selectable(true)
            .input_transform(transform)
            .link_pill(|url| {
                url.starts_with("masscode-note:").then(|| (PillStyle::new(), None))
            })
            .on_link_hover(|s: &mut App, url, _, _| {
                s.hovered.push(url.map(str::to_owned));
            })
            .render(&MarkdownStyle::neutral(true)),
    )
}

#[test]
fn input_transformed_pill_link_hover_fires() {
    let mut rt = Runtime::new(App::default(), view, (440.0, 120.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for key in ["masscode-note:direct", "masscode-note:target"] {
        let el = rt
            .elements()
            .into_iter()
            .find(|el| el.role == "link" && el.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing link {key}"));
        let x = el.rect[0] + el.rect[2] / 2.0;
        let y = el.rect[1] + el.rect[3] / 2.0;
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.hovered.last().and_then(|url| url.as_deref()),
            Some(key),
            "hover did not fire for {key}; events: {:?}",
            rt.state.hovered
        );
    }
}
