    fn probed(table: &mut Table<'_>, wait: bool) {
        let shown = std::env::var_os("PROBE_NO_HANDS").is_none();
        table.click("rail-leave");
        SHOW_THE_HANDS
        let transport = table.transport();
        transport.update(table.cx, |t, cx| {
            t.set_playing(Playing::Both, cx);
            t.set_wait(wait, cx);
        });
        table.cx.run_until_parked();
        table.cx.executor().allow_parking();
        table.press("space");
        table.tick();
    }

    /// The piece at `ms`, its poses worked out.
    fn probe_at(table: &mut Table<'_>, ms: f64) {
        let clock = table.clock();
        let from = clock.snapshot();
        let us = ((ms * 1e3) as u64).saturating_sub(from.position_us);
        clock.advance(&from, us);
        for _ in 0..4 {
            table.tick();
        }
    }

    #[gpui_kit::test]
    fn probe_dense(cx: &mut TestAppContext) {
        let mut table = Table::open_on(cx, &[], true, dense());
        probed(&mut table, false);
        let transport = table.transport();
        let timeline = transport.read_with(table.cx, |t, _| t.player().timeline.clone());
        for (at, chord) in timeline.notes().chunks(8).enumerate().take(48) {
            if at == 8 {
                crate::probe::forget();
            }
            probe_at(&mut table, chord[0].on_ms);
            for note in chord {
                table.strike(note.key);
            }
        }
        crate::probe::say("dense piece, playing");
    }

    #[gpui_kit::test]
    fn probe_wait(cx: &mut TestAppContext) {
        let mut table = Table::open_on(cx, &[], true, piece(32));
        probed(&mut table, true);
        for beat in (0..32 * 4_u32).filter(|beat| beat % 4 != 0) {
            if beat == 9 {
                crate::probe::forget();
            }
            probe_at(&mut table, f64::from(beat) * 500.);
            table.strike(72 + (beat % 4) as u8);
            table.strike(48 + (beat % 4) as u8);
        }
        crate::probe::say("simple piece, waiting");
    }
