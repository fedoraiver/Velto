//! Standalone vector pages. Printing is explicitly initiated and cancellable in
//! the local browser. No remote operation opens a browser or submits a print job.
use super::{Checked, Project, escape, parts};
use crate::model::score::{Bar, Ink, Staff};
use std::fmt::Write;

const LIMIT: usize = 16 * 1024 * 1024;
const TOO_LARGE: &str = "Print file exceeds 16 MiB. Print individual parts instead.";

struct Svg(String);
impl Ink for Svg {
    fn line(&mut self, [x, y]: [f32; 2], [a, b]: [f32; 2], w: f32) {
        if self.0.len() <= LIMIT {
            write!(
                self.0,
                "<path d=\"M{x:.2} {y:.2}L{a:.2} {b:.2}\" stroke-width=\"{w}\"/>"
            )
            .unwrap();
        }
    }

    fn oval(&mut self, [x, y]: [f32; 2], [rx, ry]: [f32; 2], hollow: bool) {
        if self.0.len() <= LIMIT {
            write!(self.0,"<ellipse cx=\"{x:.2}\" cy=\"{y:.2}\" rx=\"{rx}\" ry=\"{ry}\" fill=\"{}\" stroke-width=\"2\"/>",if hollow{"white"}else{"black"}).unwrap();
        }
    }

    fn text(&mut self, [x, y]: [f32; 2], size: f32, text: &str) {
        if self.0.len() <= LIMIT {
            write!(
                self.0,
                "<text x=\"{x:.2}\" y=\"{y:.2}\" font-size=\"{size}\" stroke=\"none\">{}</text>",
                escape(text)
            )
            .unwrap();
        }
    }
}

pub(super) fn encode(project: &Project, track: Option<&str>) -> Checked<String> {
    let parts = parts(project, track)?;
    let title = escape(&project.title);
    let mut out = Svg(format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>{title}</title><style>
@page {{size:A4;margin:14mm}} body{{margin:auto;max-width:182mm;color:black;background:white;font-family:serif}}
h1{{text-align:center}}h1,figcaption{{overflow-wrap:anywhere}}figure{{break-inside:avoid;margin:0 0 3mm}}figcaption{{font-size:11pt}}
svg{{display:block;width:100%;max-height:190mm}}text{{text-anchor:middle;dominant-baseline:central}}
button{{font:16px system-ui;padding:.5em 1em;cursor:pointer}}nav{{padding:8px;position:sticky;top:0;background:white}}
@media print{{nav{{display:none}}}}
</style><body><nav><button type="button" onclick="window.print()">Print / Save as PDF</button></nav><h1>{title}</h1>
"#
    ));
    for bar in 1..=project.bars {
        for p in &parts {
            let fragments = p.bars[bar as usize - 1].iter().map(|(_, f)| *f).collect();
            let staff = Staff::new(Bar::new(project, bar), p.clef, fragments, 720.);
            write!(out.0,"<figure><figcaption>{}</figcaption><svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" stroke=\"black\" stroke-linecap=\"round\">",escape(&p.track.name),staff.width,staff.height).unwrap();
            staff.lines(&mut out);
            for head in &staff.heads {
                staff.draw_head(&mut out, head, head.fragment.note.midi);
                if out.0.len() > LIMIT {
                    return Err(TOO_LARGE.into());
                }
            }
            out.0.push_str("</svg></figure>\n");
            if out.0.len() + 16 > LIMIT {
                return Err(TOO_LARGE.into());
            }
        }
    }
    out.0.push_str("</body></html>");
    Ok(out.0)
}
