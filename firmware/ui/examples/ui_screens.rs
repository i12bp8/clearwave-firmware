// SPDX-License-Identifier: Apache-2.0
use std::fs::{File, create_dir_all};
use std::io::{BufWriter, Write};
use std::path::PathBuf;

use clearwave_ui::{Framebuffer, HEIGHT, WIDTH};

#[path = "../fixtures/mod.rs"]
mod fixtures;

fn main() -> std::io::Result<()> {
    let directory = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/ui-screens"));
    create_dir_all(&directory)?;
    let mut frame = Framebuffer::new();
    for &(name, keys) in fixtures::VIEWS {
        fixtures::view(keys).render(&mut frame, fixtures::RADIO, fixtures::CHANNELS);
        let mut output = BufWriter::new(File::create(directory.join(format!("{name}.pbm")))?);
        writeln!(output, "P4\n{WIDTH} {HEIGHT}")?;
        for y in 0..HEIGHT {
            for x in (0..WIDTH).step_by(8) {
                let byte = (0..8).fold(0, |byte, bit| {
                    (byte << 1) | u8::from(frame.pixel(x + bit, y))
                });
                output.write_all(&[byte])?;
            }
        }
        output.flush()?;
    }
    Ok(())
}
