"""Takes one correction out of crates/verovio-sys/build.rs."""

import sys

PATH = "crates/verovio-sys/build.rs"
CHANGES = {
    "nothing": [],
    "ties-open": [("    TIES_OPEN,\n", ""), ("&str); 58]", "&str); 57]")],
    "ties-closed": [("    TIES_CLOSED,\n", ""), ("&str); 58]", "&str); 57]")],
    "slash-copy-new": [("smf::MidiEvent &event = m_midiFile->getEvent(track, i);\n\",\n);", "smf::MidiEvent event = m_midiFile->getEvent(track, i);\n\",\n);")],
    "slash-copy": [
        (
            "    for (int i = t_voice.at; i < eventCount; ++i) {\n"
            "        smf::MidiEvent &event = m_midiFile->getEvent(track, i);\n",
            "    smf::MidiEvent event;\n"
            "    for (int i = t_voice.at; i < eventCount; ++i) {\n"
            "        event = m_midiFile->getEvent(track, i);\n",
        )
    ],
}

text = open(PATH).read()
for old, new in CHANGES[sys.argv[1]]:
    assert text.count(old) == 1, old
    text = text.replace(old, new)
open(PATH, "w").write(text)
