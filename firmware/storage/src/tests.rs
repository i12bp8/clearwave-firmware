// SPDX-License-Identifier: Apache-2.0
use std::vec;
use std::vec::Vec;

use super::*;

/// A synthetic 2 MiB flash image, erased (0xFF) like a new chip.
struct Image(Vec<u8>);

impl Image {
    fn new() -> Self {
        Self(vec![0xFF; 0x20_0000])
    }

    fn put(&mut self, address: u32, bytes: &[u8]) {
        let at = address as usize;
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn channel(
        &mut self,
        base: u32,
        id: u16,
        frequency_10hz: u32,
        name: &[u8],
        modulation: u8,
        narrow: bool,
        step: u8,
    ) {
        let mut record = [0u8; 16];
        record[..4].copy_from_slice(&frequency_10hz.to_le_bytes());
        record[11] = modulation << 4;
        record[12] = if narrow { 0b10 } else { 0 };
        record[14] = step;
        self.put(base + u32::from(id) * 16, &record);
        let mut padded = [0xFFu8; 16];
        padded[..name.len()].copy_from_slice(name);
        self.put(base + NAMES + u32::from(id) * 16, &padded);
        self.put(base + ATTRIBUTES + u32::from(id) * 2, &[0x06, 0x00]); // band 6
    }

    fn state(&mut self, at: u32, magic: u32, generation: u32, slot: u8, bank: u8) {
        let mut record = [0u8; 24];
        record[..4].copy_from_slice(&magic.to_le_bytes());
        record[4..8].copy_from_slice(&generation.to_le_bytes());
        record[8..12].copy_from_slice(&100_000u32.to_le_bytes());
        record[16] = slot;
        record[17] = !slot;
        record[18] = bank;
        record[19] = !bank;
        let crc = crc32(&record[..20]);
        record[20..].copy_from_slice(&crc.to_le_bytes());
        self.put(at, &record);
    }
}

impl FlashRead for Image {
    fn read(&mut self, address: u32, out: &mut [u8]) -> bool {
        let at = address as usize;
        match self.0.get(at..at + out.len()) {
            Some(bytes) => {
                out.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }
}

const FMP1: u32 = 0x3150_4D46;
const FMP2: u32 = 0x3250_4D46;
const FMP3: u32 = 0x3350_4D46;

#[test]
fn fusion_channel_crc_matches_the_reference_algorithm() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn an_empty_radio_has_no_channels_and_fusion_defaults() {
    let storage = Storage::open(Image::new()).unwrap();
    assert_eq!(storage.bank(), (0, BankSource::None));
    assert_eq!(storage.count(), 0);
    let settings = storage.settings();
    assert_eq!(settings.squelch, 1);
    assert_eq!(settings.screen, [1030, 1030]);
    assert_eq!(storage.battery_calibration(), 2000);
    assert_eq!(
        storage.vfo(0, &settings),
        None,
        "erased VFO records decode to nothing"
    );
}

#[test]
fn channels_names_and_records_decode_in_order() {
    let mut image = Image::new();
    image.channel(0, 2, 14_552_500, b"RIDGE     ", 0, false, 4);
    image.channel(0, 40, 43_392_000, b"LOOKOUT", 1, true, 5);
    image.channel(0, 1023, 2_712_500, b"CB 15", 2, false, 14);
    image.put(ATTRIBUTES + 3 * 2, &[0x07, 0x00]); // band 7: empty
    let storage = Storage::open(image).unwrap();
    assert_eq!(storage.count(), 3);
    assert_eq!(storage.channel_at(0), Some(2));
    assert_eq!(storage.channel_at(2), Some(1023));
    assert_eq!(storage.channel_at(3), None);

    let row = storage.get(1).unwrap();
    assert_eq!(
        (row.id, row.trimmed_name(), row.frequency_10hz),
        (40, &b"LOOKOUT"[..], 43_392_000)
    );
    assert_eq!(
        storage.get(0).unwrap().trimmed_name(),
        b"RIDGE",
        "trailing spaces are trimmed"
    );
    let record = storage.channel(40).unwrap();
    assert_eq!(
        (record.modulation, record.narrow, record.step_10hz),
        (Modulation::Am, true, 2500)
    );
    assert_eq!(storage.channel(1023).unwrap().modulation, Modulation::Usb);
    assert_eq!(storage.channel(1023).unwrap().step_10hz, 900);
    assert_eq!(storage.channel(3), None);
}

#[test]
fn settings_and_vfos_follow_the_fusion_layout() {
    let mut image = Image::new();
    image.channel(0, 7, 14_600_000, b"REPEATER", 0, false, 4);
    image.put(SETTINGS, &[0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
    // VFO A shows channel 7; VFO B shows the 400 MHz frequency channel.
    let words: [u16; 6] = [7, 7, 1030, 1030, 0, 1030];
    let mut bytes = [0u8; 12];
    for (i, w) in words.iter().enumerate() {
        bytes[i * 2..i * 2 + 2].copy_from_slice(&w.to_le_bytes());
    }
    image.put(SETTINGS + 0x10, &bytes);
    image.put(SETTINGS + 0xC3, &[1, 2]);
    let mut vfo_b = [0u8; 16];
    vfo_b[..4].copy_from_slice(&43_350_000u32.to_le_bytes());
    vfo_b[14] = 1;
    image.put(VFO_RECORDS + 6 * 32 + 16, &vfo_b);
    image.put(BATTERY_CALIBRATION, &1942u16.to_le_bytes());

    let storage = Storage::open(image).unwrap();
    let settings = storage.settings();
    assert_eq!(settings.squelch, 4);
    assert_eq!(settings.dual_watch, 1);
    assert_eq!(settings.active_vfo, 1);
    assert_eq!(settings.battery_type, 2);
    let a = storage.vfo(0, &settings).unwrap();
    assert_eq!(
        (a.channel, a.name(), a.record.frequency_10hz),
        (Some(7), &b"REPEATER"[..], 14_600_000)
    );
    let b = storage.vfo(1, &settings).unwrap();
    assert_eq!(
        (b.channel, b.record.frequency_10hz, b.record.step_10hz),
        (None, 43_350_000, 500)
    );
    assert_eq!(storage.battery_calibration(), 1942);
}

#[test]
fn the_active_bank_comes_from_the_newest_valid_state_record() {
    let mut image = Image::new();
    image.channel(bank_base(2), 0, 14_500_000, b"BANK TWO", 0, false, 4);
    image.channel(bank_base(3), 0, 14_700_000, b"BANK THREE", 0, false, 4);
    image.state(STATE_A, FMP3, 7, 1, 2);
    image.state(STATE_B, FMP3, 8, 1, 3);
    let storage = Storage::open(image).unwrap();
    assert_eq!(storage.bank(), (3, BankSource::Marker));
    assert_eq!(storage.get(0).unwrap().trimmed_name(), b"BANK THREE");

    // Generation counters wrap: 0 is newer than 0xFFFF_FFFF.
    let mut image = Image::new();
    image.state(STATE_A, FMP3, u32::MAX, 0, 2);
    image.state(STATE_B, FMP3, 0, 0, 4);
    assert_eq!(resolve_bank(&mut image), Ok((4, BankSource::Marker)));

    // FMP2 ties the bank to the slot.
    let mut image = Image::new();
    image.state(STATE_A, FMP2, 1, 2, 0xAA);
    assert_eq!(resolve_bank(&mut image), Ok((2, BankSource::Marker)));

    // FMP1: { magic, index, !index }.
    let mut image = Image::new();
    image.put(STATE_B, &[0x46, 0x4D, 0x50, 0x31, 1, !1u8]);
    assert_eq!(resolve_bank(&mut image), Ok((1, BankSource::Legacy)));
    let _ = FMP1;
}

#[test]
fn a_damaged_state_is_an_error_not_a_guess() {
    let mut image = Image::new();
    image.state(STATE_A, FMP3, 3, 0, 2);
    image.0[STATE_A as usize + 18] ^= 1; // flip the bank
    assert_eq!(resolve_bank(&mut image), Err(Problem::Corrupt));
    assert!(Storage::open(image).is_err());

    // One valid copy beats a damaged one, as in Fusion.
    let mut image = Image::new();
    image.state(STATE_A, FMP3, 3, 0, 2);
    image.state(STATE_B, FMP3, 4, 0, 1);
    image.0[STATE_B as usize + 21] ^= 1; // break B's CRC
    assert_eq!(resolve_bank(&mut image), Ok((2, BankSource::Marker)));

    // Unreadable flash.
    struct Dead;
    impl FlashRead for Dead {
        fn read(&mut self, _: u32, _: &mut [u8]) -> bool {
            false
        }
    }
    assert_eq!(Storage::open(Dead).err(), Some(Problem::Io));
}

#[test]
fn battery_curves_match_fusion() {
    assert_eq!(battery_percent(840, 1), 100);
    assert_eq!(battery_percent(740, 1), 60);
    assert_eq!(battery_percent(600, 1), 0);
    assert_eq!(battery_percent(750, 2), 50);
    assert_eq!(battery_percent(760, 0), 25);
}

#[test]
fn neighbours_wrap_across_sparse_words_and_full_catalogs() {
    for ids in [
        vec![31],
        vec![0, 31, 32, 63, 512, 1023],
        (0..MR_CHANNELS).collect(),
    ] {
        let mut image = Image::new();
        for &id in &ids {
            image.channel(0, id, 14_552_500, b"TEST", 0, false, 4);
        }
        let storage = Storage::open(image).unwrap();
        for (i, &id) in ids.iter().enumerate() {
            assert_eq!(storage.channel_rank(id), Some(i));
            assert_eq!(storage.neighbour(id, true), Some(ids[(i + 1) % ids.len()]));
            assert_eq!(
                storage.neighbour(id, false),
                Some(ids[(i + ids.len() - 1) % ids.len()])
            );
        }
        assert_eq!(storage.neighbour(MR_CHANNELS, true), None);
    }
}

#[test]
fn scan_membership_exclusion_names_and_mixed_mask() {
    let mut image = Image::new();
    for (id, list) in [0, 1, 24, 25, 1].into_iter().enumerate() {
        image.channel(0, id as u16, 14_552_500, b"TEST", 0, false, 4);
        image.put(
            ATTRIBUTES + id as u32 * 2,
            &[if id == 4 { 0x86 } else { 6 }, list],
        );
    }
    image.put(0x880e, b"LOC\0");
    image.put(0xa170, &[0, 0, 128, b'M', b'I', b'X', 1, 0]);
    let catalog = Storage::open(image).unwrap();
    assert_eq!(catalog.list_label(1), *b"LOC");
    let ids = |n| {
        (0..catalog.count())
            .filter_map(|i| catalog.scan_id(i, n))
            .collect::<Vec<_>>()
    };
    assert_eq!(catalog.list_count(1), 2);
    assert_eq!(catalog.list_count(2), 0);
    assert_eq!(catalog.list_count(24), 2);
    assert_eq!(catalog.list_count(25), 3);
    assert_eq!(catalog.list_count(26), 2);
    assert_eq!(catalog.list_count(27), 0);
    assert_eq!(ids(1), [1, 3]);
    assert_eq!(ids(25), [1, 2, 3]);
    assert_eq!(ids(26), [2, 3]);
    assert!(ids(27).is_empty());
}

#[test]
fn every_stored_step_is_available_in_controls() {
    let mut sorted = STEPS_10HZ;
    sorted.sort_unstable();
    assert_eq!(sorted, clearwave_ui::STEPS_10HZ);
}

#[test]
fn timer_codes_come_from_active_bank_and_fail_independently() {
    for (light, lock, resume, expected) in [
        (61, 40, 104, (61, 40, 104)),
        (0, 0, 0, (0, 0, 0)),
        (62, 40, 1, (12, 40, 1)),
        (1, 41, 105, (1, 0, 14)),
        (255, 255, 255, (12, 0, 14)),
    ] {
        let mut image = Image::new();
        image.state(STATE_A, FMP3, 1, 0, 2);
        let base = bank_base(2) + SETTINGS;
        image.put(base + 5, &[6]);
        image.put(base + 13, &[light]);
        image.put(base + 0xad, &[resume, lock]);
        let s = Storage::open(image).unwrap().settings();
        assert_eq!((s.backlight, s.auto_lock, s.scan_resume), expected);
    }
}

#[test]
fn preview_and_bank_switch_are_transactional_and_do_not_move_boot_marker() {
    let mut image = Image::new();
    image.state(STATE_A, FMP3, 1, 0, 2);
    image.channel(bank_base(2), 7, 14_525_000, b"HOME", 0, false, 4);
    image.channel(bank_base(1), 7, 43_520_000, b"TRAVEL", 0, true, 4);
    image.put(bank_base(1) + ATTRIBUTES + 14, &[6, 2]);
    let mut s = Storage::open(image).unwrap();
    assert_eq!(
        s.preview_bank(1).unwrap().first.unwrap().trimmed_name(),
        b"TRAVEL"
    );
    assert_eq!(s.active_bank(), 2);
    assert!(!s.select_bank(5));
    assert!(!s.select_bank(0));
    assert_eq!(s.get(0).unwrap().trimmed_name(), b"HOME");
    assert!(s.select_bank(1));
    assert_eq!(s.scan_id(0, 2), Some(7));
    assert_eq!(s.list_count(2), 1);
    assert_eq!(s.get(0).unwrap().trimmed_name(), b"TRAVEL");
    assert_eq!(resolve_bank(s.flash.get_mut()), Ok((2, BankSource::Marker)));
    s.flash
        .get_mut()
        .0
        .truncate((bank_base(2) + ATTRIBUTES + 64) as usize);
    assert!(!s.select_bank(2));
    assert_eq!(s.active_bank(), 1);
    assert_eq!(s.scan_id(0, 2), Some(7));
}

#[test]
fn battery_and_receive_light_bits_are_independent() {
    let mut image = Image::new();
    image.state(STATE_A, FMP3, 1, 0, 3);
    let mut storage = Storage::open(image).unwrap();
    for byte in 0..=u8::MAX {
        storage
            .flash
            .get_mut()
            .put(bank_base(3) + SETTINGS + 0x157, &[byte]);
        let s = storage.settings();
        assert_eq!(s.battery_mode, [0, 1, 2, 2][usize::from((byte >> 2) & 3)]);
        assert_eq!(s.light_on_receive, byte >= 128);
    }
}

/// Flash with erase and program, and an optional power cut after `budget` operations.
struct Writable {
    image: Image,
    budget: Option<usize>,
    ops: usize,
}

impl FlashRead for Writable {
    fn read(&mut self, address: u32, out: &mut [u8]) -> bool {
        self.image.read(address, out)
    }
}

impl FlashWrite for Writable {
    fn erase(&mut self, address: u32) -> bool {
        if self.budget.is_some_and(|b| self.ops >= b) {
            return false;
        }
        self.ops += 1;
        let at = address as usize;
        self.image.0[at..at + 0x1000].fill(0xFF);
        true
    }
    fn program(&mut self, address: u32, data: &[u8]) -> bool {
        if self.budget.is_some_and(|b| self.ops >= b) {
            return false;
        }
        self.ops += 1;
        let at = address as usize;
        for (slot, &b) in self.image.0[at..at + data.len()].iter_mut().zip(data) {
            *slot &= b;
        }
        true
    }
}

fn writable() -> Writable {
    let mut image = Image::new();
    image.channel(0, 0, 14_552_500, b"RIDGE", 0, false, 5);
    image.channel(0, 3, 43_392_000, b"LOOKOUT", 0, true, 5);
    Writable {
        image,
        budget: None,
        ops: 0,
    }
}

fn record_at(f: &mut Writable, channel: u16) -> [u8; 16] {
    let mut r = [0u8; 16];
    f.read(u32::from(channel) * 16, &mut r);
    r
}

fn new_record() -> [u8; 16] {
    edit::channel_record(
        14_600_000,
        clearwave_ui::Modulation::Fm,
        true,
        5,
        clearwave_ui::repeater::Repeater::NONE,
        clearwave_ui::repeater::TxOptions::DEFAULT,
    )
}

#[test]
fn save_rename_list_and_delete_a_channel_in_fusion_format() {
    let mut f = writable();
    let mut s = Storage::open(&mut f).unwrap();
    assert_eq!(s.free_channel(), Some(1));
    assert!(s.edit(
        1,
        ChannelEdit::Save {
            record: new_record(),
            name: b"NEW CHAN 123",
            list: 25
        }
    ));
    assert!(s.is_channel(1));
    assert_eq!(&s.name(1)[..10], b"NEW CHAN 1");
    assert_eq!(s.channel(1).unwrap().frequency_10hz, 14_600_000);
    assert!(s.channel(1).unwrap().narrow);
    assert!(s.edit(1, ChannelEdit::Rename(b"HILL")));
    assert_eq!(&s.name(1)[..4], b"HILL");
    assert!(s.edit(1, ChannelEdit::ScanList(7)));
    assert!(s.edit(1, ChannelEdit::Delete));
    assert!(!s.is_channel(1));
    assert!(
        !s.edit(1, ChannelEdit::Rename(b"GONE")),
        "renamed an empty channel"
    );
    drop(s);
    // Neighbours are untouched, the staging intent is clear.
    assert_eq!(record_at(&mut f, 0)[..4], 14_552_500u32.to_le_bytes());
    let mut intent = [0u8; 16];
    f.read(STAGE_INTENT, &mut intent);
    assert_eq!(intent, [0xFF; 16]);
}

#[test]
fn a_power_cut_at_every_step_keeps_neighbours_and_recovery_finishes_or_discards() {
    // Count the operations of one complete save.
    let mut probe = writable();
    let mut s = Storage::open(&mut probe).unwrap();
    assert!(s.edit(
        1,
        ChannelEdit::Save {
            record: new_record(),
            name: b"CUT",
            list: 25
        }
    ));
    drop(s);
    let total = probe.ops;
    for cut in 0..total {
        let mut f = writable();
        f.budget = Some(cut);
        {
            let mut s = Storage::open(&mut f).unwrap();
            assert!(!s.edit(
                1,
                ChannelEdit::Save {
                    record: new_record(),
                    name: b"CUT",
                    list: 25
                }
            ));
        }
        f.budget = None;
        let mut s = Storage::open(&mut f).unwrap();
        let result = s.recover();
        assert!(
            !matches!(result, Recovery::Failed | Recovery::Foreign),
            "cut {cut}: {result:?}"
        );
        assert!(
            s.is_channel(0) && s.is_channel(3),
            "cut {cut} lost a neighbour"
        );
        assert_eq!(s.channel(0).unwrap().frequency_10hz, 14_552_500);
        assert_eq!(s.channel(3).unwrap().frequency_10hz, 43_392_000);
        assert_eq!(&s.name(3)[..7], b"LOOKOUT");
        // The edited channel is either absent or a valid record.
        if s.is_channel(1) {
            assert_eq!(
                s.channel(1).unwrap().frequency_10hz,
                14_600_000,
                "cut {cut}"
            );
        }
        // Editing works again afterwards.
        assert!(s.edit(
            1,
            ChannelEdit::Save {
                record: new_record(),
                name: b"AGAIN",
                list: 25
            }
        ));
    }
}

#[test]
fn foreign_staging_data_and_out_of_bank_targets_are_refused() {
    let mut f = writable();
    f.image.put(STAGE_INTENT, b"DATA");
    let mut s = Storage::open(&mut f).unwrap();
    assert_eq!(s.recover(), Recovery::Foreign);
    assert!(!s.edit(
        1,
        ChannelEdit::Save {
            record: new_record(),
            name: b"X",
            list: 25
        }
    ));
    drop(s);
    assert_eq!(f.ops, 0, "wrote despite foreign staging data");
    assert!(editable(0, 0x8000) && editable(0xC_0000, 0xC_8000));
    assert!(editable(0, 0x9000) && editable(0, 0xA000));
    assert!(!editable(0, 0xB000) && !editable(0, 0x1_0000) && !editable(0, 0x8001));
    assert!(!editable(0xC_0000, 0x8000), "another bank");
}

#[test]
fn chirp_stream_skips_unchanged_data_and_checks_records() {
    let mut f = writable();
    let mut s = Storage::open(&mut f).unwrap();
    let mut block = [0; 128];
    for at in (0..0xa178usize).step_by(128) {
        let n = 128.min(0xa178 - at);
        assert!(s.read_logical(at as u16, &mut block[..n]));
        assert!(s.import_block(at as u16, &block[..n]));
    }
    // A VFO record with an impossible frequency is refused like a channel.
    assert!(s.read_logical(0x9000, &mut block));
    block[..4].copy_from_slice(&5u32.to_le_bytes());
    assert!(!s.import_block(0x9000, &block));
    assert!(!s.import_block(0xb000, &block));
    assert!(!s.import_block(0xc000, &block));
    assert!(!s.import_block(0, &block[..16]));
    assert!(!s.import_block(1, &block));
    assert_eq!(s.flash.get_mut().ops, 0);
    assert!(s.read_logical(0x4000, &mut block));
    block[..5].copy_from_slice(b"CREST");
    assert!(s.import_block(0x4000, &block));
    assert_eq!(&s.name(0)[..5], b"CREST");
    assert!(s.read_logical(0, &mut block));
    block[12] |= 0x40;
    assert!(s.import_block(0, &block));
    block[12] &= !0x40;
    assert!(!s.import_block(0, &block));
}

#[test]
fn chirp_fills_an_empty_channel_slot() {
    // An erased slot reads 0xFF, which has the transmit-lock bit set. It is not
    // a locked channel, so a new airband channel without the lock is accepted.
    let mut f = writable();
    let mut s = Storage::open(&mut f).unwrap();
    let mut block = [0; 128];
    let at = (0..0x0c80u16).step_by(128).find(|&at| {
        s.read_logical(at, &mut block) && block[112..] == [0xFF; 16]
    });
    let at = at.expect("fixture has an empty channel slot");
    let mut record = [0u8; 16];
    record[..4].copy_from_slice(&13_110_000u32.to_le_bytes()); // 131.100 MHz
    record[10] = 0x10; // AM
    record[12] = 0x86;
    block[112..].copy_from_slice(&record);
    assert!(s.import_block(at, &block));
    let mut back = [0; 128];
    assert!(s.read_logical(at, &mut back) && back == block);
}

#[test]
fn chirp_stores_vfo_list_names_and_settings() {
    let mut f = writable();
    let mut s = Storage::open(&mut f).unwrap();
    let mut block = [0; 128];
    assert!(s.read_logical(0x8800, &mut block));
    block[0x0E..0x12].copy_from_slice(b"HAM ");
    assert!(s.import_block(0x8800, &block));
    assert!(s.read_logical(0x9000, &mut block));
    block[..4].copy_from_slice(&43_350_000u32.to_le_bytes());
    assert!(s.import_block(0x9000, &block));
    let mut tail = [0; 120];
    assert!(s.read_logical(0xa100, &mut tail));
    tail[0x5D] ^= 0x10;
    assert!(s.import_block(0xa100, &tail));
    let mut check = [0; 120];
    assert!(s.read_logical(0xa100, &mut check));
    assert_eq!(check, tail);
    assert!(s.read_logical(0x8800, &mut block));
    assert_eq!(&block[0x0E..0x12], b"HAM ");
}

/// Stock 7.x storage, shaped like the reconstructed factory flash: stock audio
/// where Fusion keeps its state, the stock logo magic, Fusion's version byte
/// never written. Channel 0 is 145.525 FM in lists 1 and 2 (band 2), channel 1
/// 433.920 narrow in list 2 at Mid power with busy lock, channel 2 empty (0x0F).
fn stock_image() -> Image {
    let mut image = Image::new();
    image.put(0x10_0000, &[0, 0, 0, 0, 0x5d, 0x0e, 0, 0]); // audio table
    image.put(0x10_1000, &[0x12; 32]);
    image.put(stock::LOGO, &[0x5A, 0x5A, 0xBC, 0x9A, 0x00, 0x04]);
    let mut r = [0u8; 16];
    r[..4].copy_from_slice(&14_552_500u32.to_le_bytes());
    r[14] = 4; // 12.5 kHz
    image.put(0, &r);
    r[..4].copy_from_slice(&43_392_000u32.to_le_bytes());
    r[12] = 0b1_01_1_0; // busy lock, Mid, narrow
    image.put(16, &r);
    image.put(stock::ATTRIBUTES, &[0xC2, 0x45, 0x0F]);
    image.put(stock::NAMES, b"RIDGE\0\0\0\0\0\0\0\0\0\0\0");
    image.put(stock::NAMES + 16, b"LOOKOUT\0\0\0\0\0\0\0\0\0");
    // VFO A on channel 0, VFO B on frequency channel 205 (400–470 MHz).
    image.put(stock::SCREEN, &[0, 0, 205, 205, 0, 205]);
    let mut vfo = [0u8; 16];
    vfo[..4].copy_from_slice(&43_350_000u32.to_le_bytes());
    image.put(stock::VFO_RECORDS + 5 * 32 + 16, &vfo);
    // Squelch 4, dual watch A, backlight 5 (2 min).
    image.put(
        stock::GENERAL,
        &[0, 4, 2, 1, 0, 0, 5, 2, 0xFF, 0, 0, 4, 1, 5, 1, 1],
    );
    // Scan resume CO, keypad lock on, TX on B, battery type 1.
    let mut options = [0xFFu8; 0x1D];
    options[5] = 1;
    options[6] = 1;
    options[0x1B] = 1;
    options[0x1C] = 1;
    image.put(stock::OPTIONS, &options);
    image
}

#[test]
fn stock_storage_is_recognised_and_read_in_its_own_map() {
    let mut image = stock_image();
    let s = Storage::open(&mut image).unwrap();
    assert_eq!(s.layout(), Layout::Stock);
    assert_eq!(s.bank(), (0, BankSource::None));
    assert_eq!(s.count(), 2);
    assert_eq!(s.by_id(0).unwrap().frequency_10hz, 14_552_500);
    assert_eq!(s.name(0)[..5], *b"RIDGE");
    assert_eq!(s.name(1)[..7], *b"LOOKOUT");
    assert!(!s.is_channel(2), "0x0F is band 7: empty");
    assert!(!s.is_channel(200), "stock has 200 channels");
    let one = s.channel(1).unwrap();
    assert!(one.narrow);
    assert_eq!(one.tx.power, Some(clearwave_ui::txpower::Level::Mid));
    assert!(one.tx.busy_lock && one.tx.tx_lock);
    assert_eq!(s.channel(0).unwrap().step_10hz, 1250);
    assert_eq!((s.scan_list(0), s.scan_list(1)), (25, 2));
    assert_eq!((s.list_count(1), s.list_count(2)), (1, 2));
    let settings = s.settings();
    assert_eq!(settings.squelch, 4);
    assert_eq!(settings.dual_watch, 1);
    assert_eq!(settings.backlight, 24);
    assert_eq!(settings.scan_resume, 4);
    assert_eq!(settings.auto_lock, 2);
    assert_eq!(settings.active_vfo, 1);
    assert_eq!(settings.battery_type, 1);
    assert_eq!(settings.screen, [0, FREQ_CHANNEL_FIRST + 5]);
    assert_eq!(s.vfo(0, &settings).unwrap().channel, Some(0));
    assert_eq!(
        s.vfo(1, &settings).unwrap().record.frequency_10hz,
        43_350_000
    );
    // One bank only.
    assert!(s.preview_bank(1).is_none());
    // Serial reads follow stock's logical map: calibration at 0x1E00, logo at 0x3000.
    let mut cal = [0u8; 4];
    assert!(s.read_logical(0x1E00, &mut cal));
    let mut logo = [0u8; 4];
    assert!(s.read_logical(0x3000, &mut logo) && logo == stock::LOGO_MAGIC);
    let mut name = [0u8; 5];
    assert!(s.read_logical(0x0F50, &mut name) && &name == b"RIDGE");
    let mut beyond = [0u8; 2];
    assert!(s.read_logical(0x4000, &mut beyond) && beyond == [0xFF; 2]);
}

#[test]
fn only_untouched_stock_storage_counts_as_stock() {
    // Fusion has run once: its version string is written.
    let mut fusion = stock_image();
    fusion.put(SETTINGS + 0x160, b"v7.0.0");
    assert_eq!(Storage::open(&mut fusion).err(), Some(Problem::Corrupt));
    // No stock logo: an unknown layout stays an error.
    let mut unknown = stock_image();
    unknown.put(stock::LOGO, &[0; 4]);
    assert_eq!(Storage::open(&mut unknown).err(), Some(Problem::Corrupt));
    // A valid Fusion marker wins over everything else.
    let mut marked = stock_image();
    marked.0[0x10_0000..0x10_2000].fill(0xFF);
    marked.state(STATE_A, 0x3350_4D46, 1, 0, 0);
    assert_eq!(Storage::open(&mut marked).unwrap().layout(), Layout::Fusion);
    // An empty radio is Fusion bank 0, as before.
    let mut empty = Image::new();
    assert_eq!(Storage::open(&mut empty).unwrap().layout(), Layout::Fusion);
}

fn stock_writable() -> Writable {
    Writable {
        image: stock_image(),
        budget: None,
        ops: 0,
    }
}

#[test]
fn stock_storage_is_read_only_until_setup() {
    let mut f = stock_writable();
    let mut s = Storage::open(&mut f).unwrap();
    assert_eq!(s.layout(), Layout::Stock);
    let save = ChannelEdit::Save {
        record: new_record(),
        name: b"NEW",
        list: 25,
    };
    assert!(!s.edit(2, save));
    assert!(!s.edit(0, ChannelEdit::Rename(b"HILL")));
    assert!(!s.edit(0, ChannelEdit::Delete));
    assert!(!s.import_block(0, &[0xFF; 128]));
    drop(s);
    assert_eq!(f.ops, 0, "wrote to stock storage");
    assert!(!Layout::Stock.editable(0, 0) && !Layout::Stock.editable(0, stock::NAMES));
}

/// A Fusion radio with apps, logs, other banks and stored firmware, set up.
fn setup_image() -> Writable {
    let mut w = writable();
    let cal: Vec<u8> = (0..512).map(|i| (i * 37 + 11) as u8).collect();
    w.image.put(0x1_0000, &cal);
    w.image.put(0x1_1000, b"F4HWNLGO");
    w.image.put(0x1_8000, &[0x42; 64]); // RF log
    w.image.put(0xC_0000, &[0x12; 16]); // bank 1
    w.image.put(0x10_2000, b"FAP1"); // a Fusion app
    w.image.put(0x2_0000, b"stored firmware!");
    w.image.put(0x1C_A000, b"firmware assets!");
    w
}

#[test]
fn setup_wipes_old_data_keeps_calibration_and_starts_on_pmr446() {
    let mut f = setup_image();
    let before = f.image.0.clone();
    assert_eq!(setup::is_set_up(&mut f), Some(false));
    let mut seen = Vec::new();
    assert!(setup::set_up(&mut f, &mut |p| seen.push(p)));
    assert_eq!(seen.last(), Some(&100));
    assert_eq!(setup::is_set_up(&mut f), Some(true));
    let after = &f.image.0;
    for (start, end) in [
        (0x1_0000, 0x1_1000),
        (0x2_0000, 0xC_0000),
        (0x1C_A000, 0x20_0000),
    ] {
        assert_eq!(after[start..end], before[start..end], "{start:#x} changed");
    }
    for &(start, end) in &setup::WIPE {
        for sector in (start..end).step_by(0x1000) {
            if ![0x0, 0x4000, 0x8000, 0xA000].contains(&sector) {
                let s = sector as usize;
                assert!(
                    after[s..s + 0x1000].iter().all(|&b| b == 0xFF),
                    "{sector:#x}"
                );
            }
        }
    }
    let s = Storage::open(&mut f).unwrap();
    assert_eq!((s.layout(), s.count()), (Layout::Fusion, 16));
    assert_eq!(s.name(15)[..6], *b"PMR 16");
    assert_eq!(s.channel(0).unwrap().frequency_10hz, 44_600_625);
    assert!(s.channel(0).unwrap().narrow);
    assert_eq!((s.list_count(1), s.list_label(1)), (16, *b"PMR"));
    let settings = s.settings();
    assert_eq!((settings.screen[0], settings.dual_watch), (0, 0));
}

#[test]
fn a_power_cut_anywhere_in_setup_leaves_it_unfinished_and_it_can_rerun() {
    let mut probe = setup_image();
    assert!(setup::set_up(&mut probe, &mut |_| {}));
    for cut in (0..probe.ops).step_by(7).chain([probe.ops - 1]) {
        let mut f = setup_image();
        f.budget = Some(cut);
        assert!(!setup::set_up(&mut f, &mut |_| {}), "cut {cut}");
        assert_eq!(setup::is_set_up(&mut f), Some(false), "cut {cut}");
        assert_eq!(
            f.image.0[0x1_0000..0x1_0200],
            probe.image.0[0x1_0000..0x1_0200]
        );
        f.budget = None;
        assert!(setup::set_up(&mut f, &mut |_| {}), "rerun after cut {cut}");
        assert_eq!(f.image.0, probe.image.0, "rerun after cut {cut} differs");
    }
}

#[test]
fn squelch_thresholds_follow_fusion_from_calibration() {
    // Fusion's documented example values: VHF and UHF calibration for level 1.
    assert_eq!(squelch_thresholds([50, 40, 65, 70, 90, 100]), [25, 40, 127, 70, 90, 200]);
    assert_eq!(squelch_thresholds([10, 5, 90, 100, 90, 100]), [5, 3, 127, 100, 90, 200]);
    assert_eq!(squelch_thresholds([5, 2, 60, 120, 252, 126]), [2, 0, 120, 122, 254, 252]);
    assert_eq!(squelch_thresholds([255; 6]), [127, 255, 127, 127, 255, 255]);
    let mut image = Image::new();
    for (i, b) in [50u8, 40, 65, 70, 90, 100].iter().enumerate() {
        image.put(0x1_0060 + 3 + i as u32 * 0x10, &[*b]); // VHF, level 3
        image.put(0x1_0000 + 3 + i as u32 * 0x10, &[b / 2]); // UHF, level 3
    }
    let s = Storage::open(&mut image).unwrap();
    assert_eq!(s.squelch(3).at(17_399_999), [25, 40, 127, 70, 90, 200]);
    assert_eq!(s.squelch(3).at(17_400_000), [12, 20, 64, 35, 45, 100]);
    assert_eq!(s.squelch(0).at(44_600_625), SQUELCH_OPEN);
}
