// For a while (#189): MEI scores of what was not yet followed, by family and number.

use std::fmt::Write as _;

const DEFS: &str = r#"<scoreDef meter.count="4" meter.unit="4">"#;
const STAFF: &str = r#"<staffDef n="1" lines="5" clef.shape="G" clef.line="2"/>"#;

fn whole(layer: &str, after: &str, more: &str) -> String {
    format!(
        r##"<mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0"><meiHead><fileDesc><titleStmt><title>Dance</title></titleStmt><pubStmt/></fileDesc></meiHead><music><body><mdiv><score>{DEFS}<staffGrp>{STAFF}</staffGrp></scoreDef><section><section xml:id="A"><measure n="1"><staff n="1"><layer n="1">{layer}</layer></staff>{after}</measure>{more}</section></section></score></mdiv></body></music></mei>"##
    )
}

fn mei(layer: &str, after: &str) -> String {
    whole(layer, after, "")
}

fn note(id: &str, name: char, dur: u8, more: &str) -> String {
    format!(r#"<note xml:id="{id}" pname="{name}" oct="4" dur="{dur}" {more}/>"#)
}

fn measure(layer: &str) -> String {
    format!(r#"<measure n="2"><staff n="1"><layer n="1">{layer}</layer></staff></measure>"#)
}

/// The music of a score played twice.
fn twice(score: &str) -> String {
    score.replacen(
        "<section>",
        r##"<section><expansion xml:id="e" plist="#A #A #A"/>"##,
        1,
    )
}

fn stems(all: &mut Vec<String>) {
    let same = |id: &str| format!(r##"stem.sameas="#{id}""##);
    let n = note;
    let four = |a: &str, b: &str, c: &str| {
        [n("a", 'c', 8, a), n("b", 'e', 8, b), n("c", 'g', 8, c)].concat()
    };
    let beam = |notes: &str| format!("<beam>{notes}</beam>");
    let (a, b, c) = (same("a"), same("b"), same("c"));
    for notes in [
        four(&a, "", ""),
        four(&b, &a, ""),
        four(&b, &c, ""),
        four(&b, &c, &a),
        four(&c, &c, ""),
        four(&b, &b, &b),
    ] {
        all.push(mei(&notes, ""));
        all.push(mei(&beam(&notes), ""));
        all.push(twice(&mei(&beam(&notes), "")));
        all.push(mei(&format!("<chord dur=\"4\">{notes}</chord>"), ""));
    }
    let voices = |one: &str, other: &str| mei(&format!("{one}</layer><layer n=\"2\">{other}"), "");
    let two = |to: [&str; 2]| {
        let to = to.map(|to| same(to));
        [n("x", 'a', 8, &to[0]), n("y", 'b', 8, &to[1])].concat()
    };
    let three = four("", "", "");
    for other in [
        beam(&two(["a", "b"])),
        beam(&two(["b", "a"])),
        beam(&two(["c", "c"])),
        two(["a", "b"]),
        format!("<chord dur=\"8\">{}</chord>", two(["a", "b"])),
        format!("<fTrem beams=\"2\">{}</fTrem>", two(["a", "b"])),
        format!("<graceGrp>{}</graceGrp>", two(["a", "b"])),
        format!("<app><lem/><rdg>{}</rdg></app>", beam(&two(["a", "b"]))),
    ] {
        for one in [three.clone(), beam(&three)] {
            let score = voices(&one, &other);
            all.push(twice(&score));
            all.push(score);
        }
    }
    // From one end of a piece to the other.
    let middle = measure(&n("z", 'c', 4, "").replace(" xml:id=\"z\"", "").repeat(16)).repeat(60);
    let last = measure(&beam(&two(["a", "b"])));
    all.push(whole(&beam(&three), "", &format!("{middle}{last}")));
}

fn spans(all: &mut Vec<String>) {
    let grace = r#"<graceGrp xml:id="g"><note xml:id="h" grace="acc" pname="b" oct="4" dur="8"/></graceGrp>"#;
    let chord = grace
        .replace("<note", "<chord grace=\"acc\" dur=\"8\"><note")
        .replace("/></graceGrp>", "/></chord></graceGrp>");
    let layer = format!("{grace}{}", note("a", 'c', 4, "") + &note("b", 'e', 4, ""));
    let chords = layer.replace(grace, &chord);
    let alone = layer.replace(grace, r#"<graceGrp xml:id="g"/>"#);
    let tremolo = layer
        .replace("graceGrp", "fTrem")
        .replace("grace=\"acc\"", "");
    for layer in [&layer, &chords, &alone, &tremolo] {
        for kind in [
            "slur",
            "phrase",
            "tie",
            "lv",
            "gliss",
            "hairpin form=\"cres\" niente=\"true\"",
            "hairpin form=\"dim\" niente=\"true\"",
            "octave dis=\"8\" dis.place=\"above\"",
            "bracketSpan func=\"unclear\"",
            "annot type=\"score\"",
            "trill extender=\"true\"",
            "pedal dir=\"down\" func=\"sustain\" form=\"line\"",
        ] {
            for (from, to) in [
                ("g", "g"),
                ("h", "h"),
                ("a", "a"),
                ("g", "a"),
                ("a", "g"),
                ("b", "a"),
            ] {
                let line = format!(r##"<{kind} staff="1" startid="#{from}" endid="#{to}"/>"##);
                all.push(mei(layer, &line));
            }
        }
    }
}

fn notes_of_the_score(all: &mut Vec<String>) {
    let layer = note("a", 'c', 4, "") + &note("b", 'e', 4, "");
    let long: String = measure(
        &note("z", 'c', 4, "")
            .replace(" xml:id=\"z\"", "")
            .repeat(16),
    )
    .repeat(40);
    let last = measure(&note("c", 'c', 4, ""));
    let ends = r##"startid="#a" endid="#c""##;
    let annot = |more: &str, held: &str| {
        format!(r#"<annot xml:id="n" type="score" staff="1" {more}>{held}</annot>"#)
    };
    for note in [
        annot(r##"startid="#a" endid="#b" plist="#a #b""##, "said"),
        annot(r##"startid="#a" endid="#b" plist="#n #n""##, "said"),
        annot(r##"tstamp="1" tstamp2="0m+3" plist="#A #none""##, ""),
        annot(r##"tstamp="1" tstamp2="900m+3""##, "said"),
        annot(r##"plist="#a #b""##, "said"),
        annot(r##"startid="#a""##, "<rend>said</rend>"),
        annot(ends, "said <rend>more</rend> again"),
        annot(ends, &annot(ends, &annot(ends, "said"))),
        annot(ends, "<p>said</p>"),
        annot(r##"startid="#A" endid="#A""##, "said"),
        annot(ends, "said").replace(" staff=\"1\"", ""),
        annot(ends, "said").replace("staff=\"1\"", "staff=\"7\""),
    ] {
        let score = whole(&layer, &note, &format!("{long}{last}"));
        all.push(twice(&score));
        all.push(score);
    }
}

fn slides(all: &mut Vec<String>) {
    let run = |count: usize| r#"<note pname="c" oct="4" dur="16"/>"#.repeat(count);
    for signs in [
        r#"<accid accid="s"/>"#,
        r#"<accid accid="s" func="edit"/>"#,
        r#"<accid accid="s" place="above"/>"#,
        r#"<accid accid="s" place="below"/>"#,
        r#"<accid accid="s" ploc="c" oloc="9"/>"#,
        r#"<accid accid="s" glyph.num="U+0000"/>"#,
        r#"<accid accid.ges="s"/>"#,
        r#"<accid accid="s" ho="2000vu"/>"#,
    ] {
        for (from, to) in [("c", "d"), ("d", "c"), ("c", "c")] {
            for (count, oct) in [(1, 4), (80, 4), (140, 4), (20, 9)] {
                let place = |of: &str, at: usize| {
                    let (id, held) = if at == 0 { ("a", "") } else { ("b", signs) };
                    let oct = if at == 0 { 4 } else { oct };
                    format!(
                        r#"<note xml:id="{id}" pname="{of}" oct="{oct}" dur="16">{held}</note>"#
                    )
                };
                let layer = [place(from, 0), run(count), place(to, 1)].concat();
                let layer = layer.replace("<layer>", "");
                let line = r##"<gliss staff="1" startid="#a" endid="#b"/>"##;
                all.push(mei(&layer, line));
            }
        }
    }
    let pair = |more: &str| {
        note("a", 'c', 4, "")
            + &note("b", 'e', 4, more).replace("/>", "><accid accid=\"s\"/></note>")
    };
    let line = |more: &str| format!(r##"<gliss staff="1" startid="#a" endid="#b" {more}/>"##);
    for more in [
        "visible=\"false\"",
        "head.visible=\"false\"",
        "stem.visible=\"false\"",
        "dots=\"4\"",
    ] {
        all.push(mei(&pair(more), &line("")));
        let far = pair(more).replace("oct=\"4\" dur=\"4\" visible", "oct=\"3\" dur=\"4\" visible");
        all.push(mei(&far, &line("lform=\"wavy\"")));
    }
    for more in [
        "lform=\"wavy\"",
        "lform=\"dotted\"",
        "lwidth=\"200000000px\"",
        "lwidth=\"2000000000px\"",
        "lwidth=\"-5vu\"",
        "lwidth=\"px\"",
    ] {
        all.push(mei(&pair(""), &line(more)));
    }
    // Its two notes one over the other, or the other way round, or on two lines.
    let over = format!(
        "{}</layer><layer n=\"2\">{}",
        note("a", 'c', 4, ""),
        note("b", 'c', 4, "")
            .replace("oct=\"4\"", "oct=\"6\"")
            .replace("/>", "><accid accid=\"s\"/></note>")
    );
    all.push(mei(&over, &line("")));
    all.push(mei(&over, &line("lform=\"wavy\"")));
    let sung = format!("<chord dur=\"4\">{}</chord>", pair(""));
    all.push(mei(&sung, &line("")));
    let long: String = measure(&run(16)).repeat(60);
    for (from, to) in [('c', 'd'), ('d', 'c'), ('c', 'b')] {
        for sign in ["", "func=\"edit\"", "place=\"above\"", "place=\"below\""] {
            let last = measure(
                &(run(9)
                    + &note("b", to, 4, "")
                        .replace("/>", &format!("><accid accid=\"s\" {sign}/></note>"))),
            );
            all.push(whole(
                &note("a", from, 4, ""),
                &line("lform=\"wavy\""),
                &format!("{long}{last}"),
            ));
            all.push(whole(&note("a", from, 4, ""), &line(""), &last));
        }
    }
}

fn drawings(all: &mut Vec<String>) {
    let layer = note("a", 'c', 4, "") + &note("b", 'e', 4, "");
    let svg = |size: &str, held: &str| {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" id="q" {size}>{held}</svg>"#)
    };
    let path = r#"<path d="M0 0 L9 9"/>"#;
    let symbols = |held: &str| {
        let table =
            format!(r#"<symbolTable><symbolDef xml:id="s">{held}</symbolDef></symbolTable>"#);
        let score = mei(
            &layer,
            r##"<turn staff="1" startid="#a" altsym="#s"/><mordent staff="1" startid="#b" altsym="#s"/><trill staff="1" startid="#b" altsym="#s"/>"##,
        );
        score.replace(DEFS, &format!("{DEFS}{table}"))
    };
    let head = |held: &str| {
        mei(&layer, "").replace(DEFS, &format!("{DEFS}<pgHead><fig>{held}</fig></pgHead>"))
    };
    for size in [
        "",
        r#"width="100" height="100""#,
        r#"width="2000000000" height="2000000000""#,
        r#"width="200000000" height="200000000""#,
        r#"width="-200000000" height="-200000000""#,
        r#"width="x" height="99999999999999999999""#,
    ] {
        for held in ["", path] {
            all.push(head(&svg(size, held)));
            all.push(symbols(&svg(size, held)));
            all.push(symbols(&svg(size, held).repeat(3)));
        }
    }
    for held in ["", "<p/>", "text", "<fig/>"] {
        all.push(head(held));
        all.push(symbols(held));
    }
    for size in [
        "100px",
        "200000000px",
        "2000000000px",
        "-200000000px",
        "30000000vu",
        "-30000000vu",
        "px",
        "vu",
        "0px",
        "5",
    ] {
        let image = format!(r#"<graphic target="a.png" width="{size}" height="{size}"/>"#);
        all.push(symbols(&image));
        all.push(head(&image));
        let zones = format!(
            r#"<facsimile><surface>{image}<zone xml:id="z" ulx="0" uly="0" lrx="9" lry="9"/></surface></facsimile><body>"#
        );
        all.push(
            mei(&layer, "")
                .replace("<body>", &zones)
                .replace("<measure n", "<measure facs=\"#z\" n"),
        );
    }
    // Drawn as many times as it is named.
    let many = r##"<turn staff="1" startid="#a" altsym="#s"/>"##.repeat(3_000);
    all.push(symbols(&svg("", &path.repeat(30_000))).replacen("<turn", &format!("{many}<turn"), 1));
}

fn copies(all: &mut Vec<String>) {
    for (a, b) in [("a", "b"), ("b", "a"), ("none", "none"), ("b", "c")] {
        let layer = note("a", 'c', 4, &format!("copyof=\"#{a}\""))
            + &note("b", 'e', 4, &format!("copyof=\"#{b}\""))
            + "<note copyof=\"#a\" dur=\"4\"/>";
        all.push(mei(&layer, ""));
        all.push(twice(&mei(&layer, "")));
        let held = format!("<beam copyof=\"#{a}\" xml:id=\"c\">{layer}</beam>");
        all.push(twice(&mei(&held, "")));
    }
    let score = mei(&note("a", 'c', 4, ""), "");
    all.push(twice(
        &score.replace("<measure n", "<measure copyof=\"#A\" n"),
    ));
}

fn places(all: &mut Vec<String>) {
    let line = measure(
        &note("z", 'c', 4, "")
            .replace(" xml:id=\"z\"", "")
            .repeat(16),
    )
    .repeat(60);
    let score = whole(&note("a", 'c', 4, ""), "", &line);
    for size in [
        "0px",
        "0vu",
        "200000000px",
        "-200000000px",
        "2000000000px",
        "20000vu",
        "-20000vu",
        "23000000vu",
        "-23000000vu",
        "99999999999999999999vu",
        "px",
    ] {
        for name in ["spacing.staff", "spacing.system", "vu.height"] {
            all.push(score.replace("<scoreDef ", &format!("<scoreDef {name}=\"{size}\" ")));
        }
        let own = STAFF.replace("n=\"1\"", &format!("n=\"1\" spacing=\"{size}\""));
        all.push(score.replace(STAFF, &own));
        let two = format!(
            "<staffGrp symbol=\"brace\">{own}{}</staffGrp>",
            own.replace("n=\"1\"", "n=\"2\"")
        );
        all.push(score.replace(STAFF, &two));
    }
}

fn trembling(all: &mut Vec<String>) {
    for (num, base) in [
        (2_000_000_000, 1),
        (1, 2_000_000_000),
        (2_000_000_000, 2_000_000_000),
        (0, 0),
        (-3, 2),
        (3, -2),
        (900_000, 1),
        (999_983, 999_979),
    ] {
        let ratio = format!("num=\"{num}\" numbase=\"{base}\"");
        let held = |more: &str| note("a", 'c', 2, &format!("stem.mod=\"3slash\" {more}"));
        all.push(mei(&format!("<bTrem {ratio}>{}</bTrem>", held("")), ""));
        all.push(mei(&format!("<bTrem>{}</bTrem>", held(&ratio)), ""));
        all.push(mei(
            &format!("<tuplet {ratio}><bTrem>{}</bTrem></tuplet>", held("")),
            "",
        ));
        all.push(mei(
            &format!(
                "<bTrem><chord dur=\"2\" stem.mod=\"6slash\" {ratio}>{}{}</chord></bTrem>",
                note("b", 'e', 2, ""),
                note("c", 'g', 2, "")
            ),
            "",
        ));
    }
}

fn old(all: &mut Vec<String>) {
    for version in ["2013", "3.0.0", "4.0.0"] {
        for said in [
            "",
            " ",
            "p",
            "r",
            "s",
            "8p",
            "-8p",
            "99999999999p",
            "99999999999999999999999999999999999999999999s",
            "2000000000p",
            "0r",
        ] {
            let layer = note("a", 'c', 4, &format!("dur.ges=\"{said}\"")) + &note("b", 'e', 4, "");
            all.push(
                mei(&layer, "").replace("meiversion=\"5.0\"", &format!("meiversion=\"{version}\"")),
            );
        }
    }
}

fn beats(all: &mut Vec<String>) {
    let a = note("a", 'c', 8, "") + &note("b", 'e', 8, "");
    for unit in [1, 2, 8, 16, 64, 128] {
        for count in [40, 400] {
            let meter = format!("<meterSig count=\"4\" unit=\"{unit}\"/>");
            let repeats = "<beatRpt/>".repeat(count);
            all.push(mei(&format!("{a}{meter}{repeats}"), ""));
            all.push(mei(&format!("{meter}{a}{repeats}"), ""));
            all.push(mei(
                &format!(
                    "{a}{meter}<beatRpt/>{}{repeats}",
                    meter.replace(&format!("\"{unit}\""), "\"4\"")
                ),
                "",
            ));
            all.push(
                mei(&format!("{a}{repeats}"), "")
                    .replace("meter.unit=\"4\"", &format!("meter.unit=\"{unit}\"")),
            );
        }
    }
    for count in [5_000, 20_000, 60_000] {
        all.push(mei(&format!("{a}{}", "<beatRpt/>".repeat(count)), ""));
    }
}

fn wedges(all: &mut Vec<String>) {
    let layer = r#"<note pname="c" oct="4" dur="4"/>"#.repeat(4);
    for form in ["cres", "dim"] {
        for start in [0.0, 1.0, 2.5, 3.99, 4.5, 4.999, 5.0] {
            for step in [0.0001, 0.001, 0.01] {
                let mut lines = String::new();
                for n in 1..400 {
                    let end = start + step * f64::from(n);
                    write!(lines, r#"<hairpin staff="1" form="{form}" niente="true" tstamp="{start}" tstamp2="0m+{end:.4}"/>"#).unwrap();
                }
                all.push(mei(&layer, &lines));
            }
        }
        // Between two words, and across a barline.
        for end in [
            "0m+2", "0m+2.01", "0m+2.2", "0m+3", "1m+0", "1m+0.01", "1m+1",
        ] {
            let line = format!(
                r#"<dynam staff="1" tstamp="1.9">sempre forte</dynam><hairpin staff="1" form="{form}" niente="true" tstamp="1.95" tstamp2="{end}"/><dynam staff="1" tstamp="2.21">molto piano</dynam>"#
            );
            all.push(whole(&layer, &line, &measure(&layer)));
        }
    }
}

fn voices(all: &mut Vec<String>) {
    for layers in 1..=4 {
        for measures in [1, 10, 20, 40] {
            let staff = |first: &str| {
                let layer =
                    |n| format!("<layer n=\"{n}\">{first}{}</layer>", "<beatRpt/>".repeat(3));
                (1..=layers).map(layer).collect::<String>()
            };
            let first = staff(r#"<note pname="c" oct="4" dur="4"/>"#);
            let next = staff("<beatRpt/>");
            let bare = |layers: &str| {
                let layers = layers.strip_prefix("<layer n=\"1\">").unwrap();
                layers.strip_suffix("</layer>").unwrap().to_owned()
            };
            all.push(whole(
                &bare(&first),
                "",
                &measure(&bare(&next)).repeat(measures),
            ));
        }
    }
}

fn figures(all: &mut Vec<String>) {
    let layer = note("a", 'c', 4, "");
    for (turns, paths) in [
        (300, 0),
        (3_000, 0),
        (1, 1_000),
        (300, 1_000),
        (300, 30_000),
        (3_000, 3_000),
    ] {
        let path = r#"<path d="M0 0 L9 9"/>"#.repeat(paths);
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg">{path}</svg>"#);
        let table =
            format!(r#"<symbolTable><symbolDef xml:id="s">{svg}</symbolDef></symbolTable>"#);
        let turn = r##"<turn staff="1" startid="#a" altsym="#s"/>"##.repeat(turns);
        all.push(mei(&layer, &turn).replace(DEFS, &format!("{DEFS}{table}")));
    }
}

/// All of them, each family by its letter.
#[allow(clippy::type_complexity)]
pub fn scores() -> Vec<(String, String)> {
    let families: [(char, fn(&mut Vec<String>)); 13] = [
        ('a', stems),
        ('b', spans),
        ('c', notes_of_the_score),
        ('d', slides),
        ('e', drawings),
        ('f', copies),
        ('g', places),
        ('h', trembling),
        ('i', old),
        ('j', beats),
        ('k', wedges),
        ('l', voices),
        ('m', figures),
    ];
    let mut all = Vec::new();
    for (letter, family) in families {
        // The others were tried first.
        if letter < 'l' {
            continue;
        }
        let mut scores = Vec::new();
        family(&mut scores);
        let named = scores.into_iter().enumerate();
        all.extend(named.map(|(n, score)| (format!("{letter}{n}"), score)));
    }
    all
}
