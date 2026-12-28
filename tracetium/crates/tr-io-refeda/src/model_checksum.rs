//! The checksum of an embedded STEP model.

/// `MODEL.CHECKSUM` of a body and `CHECKSUM` of its model record, from the unpacked bytes of the model: the sum of
/// (index from zero × byte) plus the first byte, as a signed 32-bit number (measured on 60 models). RefEDA drops a
/// model without a word when the value in the body is another one.
pub(crate) fn model_checksum(step: &[u8]) -> i32 {
    let first = step.first().map_or(0, |b| i32::from(*b));
    step.iter().enumerate().fold(first, |sum, (i, b)| {
        // the index wraps like the sum does
        sum.wrapping_add((i as i32).wrapping_mul(i32::from(*b)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The value the reference tool accepted for this model: the box of the sample library, moved off its centre.
    #[test]
    fn the_checksum_of_a_model_is_the_measured_one() {
        let moved = crate::sample::SAMPLE_MODEL_STEP
            .split('(')
            .map(|part| {
                let mut v: Vec<&str> = part.split(',').collect();
                if v.len() >= 3 && (v[0] == "-0.8" || v[0] == "0.8") {
                    v[0] = if v[0] == "0.8" { "1.5" } else { "-0.1" };
                    v[1] = if v[1] == "0.4" { "0.7" } else { "-0.1" };
                }
                v.join(",")
            })
            .collect::<Vec<_>>()
            .join("(");
        assert_eq!(model_checksum(moved.as_bytes()), 1_355_798_336);
    }

    #[test]
    fn the_sum_wraps_to_a_signed_number() {
        assert_eq!(model_checksum(b""), 0);
        assert_eq!(model_checksum(&[7]), 7);
        assert_eq!(model_checksum(&[1, 2, 3]), 1 + 2 + 2 * 3);
        // 255 · (0 + 1 + … + 5999) + 255 = 4 589 235 255, less 2^32
        assert_eq!(model_checksum(&[255; 6000]), 294_267_959);
    }
}
