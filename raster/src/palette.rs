use super::{Error, Reader};
use tiff::tags::Tag;

/// The TIFF decoder supports compressed grayscale sample planes but rejects the identical
/// index plane of a palette image. Read the palette separately and let it decode indices as
/// BlackIsZero. Only the in-memory IFD is adjusted while constructing the decoder's view.
pub(super) fn indices(reader: &mut Reader, page: usize) -> Result<Vec<[u8; 4]>, Error> {
    let bits = reader.get_tag_u32(Tag::BitsPerSample)?;
    if !matches!(bits, 1 | 2 | 4 | 8 | 16)
        || reader
            .find_tag_unsigned::<u16>(Tag::SamplesPerPixel)?
            .unwrap_or(1)
            != 1
    {
        return Err("Unsupported TIFF palette layout".into());
    }
    let colors = reader.get_tag_u16_vec(Tag::ColorMap)?;
    let n = 1usize << bits;
    if colors.len() != 3 * n {
        return Err("Invalid TIFF color map".into());
    }
    let table = (0..n)
        .map(|i| {
            let channel = |offset| (colors[i + offset] >> 8) as u8;
            [channel(0), channel(n), channel(2 * n), 255]
        })
        .collect();
    let base = usize::try_from(reader.ifd_pointer().ok_or("Missing TIFF directory")?.0)?;
    let bytes = reader.inner().get_mut();
    let little = bytes.starts_with(b"II");
    let integer = |data: &[u8]| -> u64 {
        if little {
            data.iter().rev().fold(0, |n, b| n * 256 + u64::from(*b))
        } else {
            data.iter().fold(0, |n, b| n * 256 + u64::from(*b))
        }
    };
    let big = integer(&bytes[2..4]) == 43;
    let (count_size, entry_size, slot) = if big { (8, 20, 12) } else { (2, 12, 8) };
    let directory = bytes
        .get_mut(base..)
        .ok_or("Invalid TIFF directory offset")?;
    let (count, entries) = directory
        .split_at_mut_checked(count_size)
        .ok_or("Truncated TIFF directory")?;
    let count = usize::try_from(integer(count))?;
    let mut offset = None;
    for (i, entry) in entries.chunks_exact(entry_size).take(count).enumerate() {
        if integer(&entry[..2]) == 262
            && integer(&entry[2..4]) == 3
            && integer(&entry[4..slot]) == 1
            && integer(&entry[slot..slot + 2]) == 3
        {
            offset = Some(i * entry_size + slot + usize::from(!little));
            break;
        }
    }
    let byte = offset.ok_or("Missing TIFF palette interpretation")?;
    entries[byte] = 1;
    let result = reader.seek_to_image(page);
    reader.inner().get_mut()[base + count_size + byte] = 3;
    result?;
    Ok(table)
}
