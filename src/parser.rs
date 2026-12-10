use std::fmt;
use std::path::Path;

use rustitch::{StitchCommand, jef, pes, vp3};

use crate::model::{
    ColorRgb, EmbroideryPattern, Movement, MovementKind, PatternBounds, PatternPoint,
};

pub trait EmbroideryParser: Send + Sync {
    fn parse(&self, path: &Path, data: &[u8]) -> Result<EmbroideryPattern, ParseError>;
}

#[derive(Clone, Debug)]
pub struct ParseError(String);

impl ParseError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for ParseError {}

pub struct RustitchEmbroideryParser;

impl EmbroideryParser for RustitchEmbroideryParser {
    fn parse(&self, path: &Path, data: &[u8]) -> Result<EmbroideryPattern, ParseError> {
        match path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("pes") => self.parse_pes(data),
            Some("jef") => {
                let (commands, colors) =
                    jef::parse(data).map_err(|error| ParseError::new(error.to_string()))?;
                convert_commands(&commands, colors, "JEF")
            }
            Some("vp3") => {
                let (commands, colors) =
                    vp3::parse(data).map_err(|error| ParseError::new(error.to_string()))?;
                convert_commands(&commands, colors, "VP3")
            }
            _ => Err(ParseError::new("Unsupported embroidery file format.")),
        }
    }
}

impl RustitchEmbroideryParser {
    fn parse_pes(&self, data: &[u8]) -> Result<EmbroideryPattern, ParseError> {
        let design = pes::parse(data).map_err(|error| ParseError::new(error.to_string()))?;
        let stitch_data_offset = design.header.pec_offset as usize + 532;
        let stitch_data = data
            .get(stitch_data_offset..)
            .ok_or_else(|| ParseError::new("The PEC stitch data section is outside the file."))?;
        let commands = decode_pec_stitches(stitch_data)?;
        convert_design(&design, &commands)
    }
}

fn convert_design(
    design: &pes::PesDesign,
    commands: &[StitchCommand],
) -> Result<EmbroideryPattern, ParseError> {
    let colors = design
        .pec_header
        .color_indices
        .iter()
        .map(|&index| {
            let palette_index = (index as usize).min(pes::PEC_PALETTE.len() - 1);
            pes::PEC_PALETTE[palette_index]
        })
        .collect();
    convert_commands(commands, colors, "PES")
}

fn convert_commands(
    commands: &[StitchCommand],
    colors: Vec<(u8, u8, u8)>,
    format_name: &str,
) -> Result<EmbroideryPattern, ParseError> {
    let mut x = 0.0_f32;
    let mut y = 0.0_f32;
    let mut color_index = 0_usize;
    let mut movements = Vec::new();
    let mut stitch_count = 0_usize;
    let mut normal_min = PatternPoint {
        x: f32::INFINITY,
        y: f32::INFINITY,
    };
    let mut normal_max = PatternPoint {
        x: f32::NEG_INFINITY,
        y: f32::NEG_INFINITY,
    };

    for command in commands {
        let (dx, dy, kind) = match command {
            StitchCommand::Stitch { dx, dy } => (*dx as f32, *dy as f32, MovementKind::Stitch),
            StitchCommand::Jump { dx, dy } => (*dx as f32, *dy as f32, MovementKind::Jump),
            StitchCommand::ColorChange => {
                color_index = color_index.saturating_add(1);
                continue;
            }
            StitchCommand::Trim => continue,
            StitchCommand::End => break,
        };

        let from = PatternPoint { x, y };
        x += dx;
        y += dy;
        let to = PatternPoint { x, y };

        if kind == MovementKind::Stitch {
            stitch_count += 1;
            normal_min.x = normal_min.x.min(from.x).min(to.x);
            normal_min.y = normal_min.y.min(from.y).min(to.y);
            normal_max.x = normal_max.x.max(from.x).max(to.x);
            normal_max.y = normal_max.y.max(from.y).max(to.y);
        }

        movements.push(Movement {
            from,
            to,
            kind,
            color_index,
        });
    }

    if stitch_count == 0 {
        return Err(ParseError::new(format!(
            "The {format_name} file contains no renderable stitches."
        )));
    }

    let mut color_section_count = 0_usize;
    let mut previous_color = None;
    for movement in movements
        .iter()
        .filter(|movement| movement.kind == MovementKind::Stitch)
    {
        if previous_color != Some(movement.color_index) {
            color_section_count += 1;
            previous_color = Some(movement.color_index);
        }
    }

    Ok(EmbroideryPattern {
        movements,
        colors: colors
            .into_iter()
            .map(|(r, g, b)| ColorRgb { r, g, b })
            .collect(),
        bounds: PatternBounds {
            min_x: normal_min.x,
            max_x: normal_max.x,
            min_y: normal_min.y,
            max_y: normal_max.y,
        },
        stitch_count,
        color_section_count,
    })
}

fn decode_pec_stitches(data: &[u8]) -> Result<Vec<StitchCommand>, ParseError> {
    let mut commands = Vec::new();
    let mut position = 0_usize;

    while position < data.len() {
        let first = take_byte(data, &mut position)?;
        if first == 0xff {
            let second = take_byte(data, &mut position)?;
            if second == 0x00 {
                commands.push(StitchCommand::End);
                return Ok(commands);
            }
            return Err(ParseError::new(format!(
                "Invalid PEC end marker at byte {position}."
            )));
        }

        if first == 0xfe {
            let second = take_byte(data, &mut position)?;
            if second == 0xb0 {
                take_byte(data, &mut position)?;
                commands.push(StitchCommand::ColorChange);
                continue;
            }
            return Err(ParseError::new(format!(
                "Invalid PEC color change at byte {position}."
            )));
        }

        let (x, jump_x, trim_x) = decode_coordinate(data, &mut position, first)?;
        let second = take_byte(data, &mut position)?;
        let (y, jump_y, trim_y) = decode_coordinate(data, &mut position, second)?;

        let jump = jump_x || jump_y;
        let trim = trim_x || trim_y;
        if trim {
            commands.push(StitchCommand::Trim);
        }
        if jump || trim {
            commands.push(StitchCommand::Jump { dx: x, dy: y });
        } else {
            commands.push(StitchCommand::Stitch { dx: x, dy: y });
        }
    }

    Err(ParseError::new(
        "The PEC stitch data section has no valid end marker.",
    ))
}

fn decode_coordinate(
    data: &[u8],
    position: &mut usize,
    first: u8,
) -> Result<(i16, bool, bool), ParseError> {
    if first & 0x80 == 0 {
        return Ok((signed_7(first), false, false));
    }

    let second = take_byte(data, position)?;
    Ok((
        signed_12(((first as u16) << 8) | second as u16),
        first & 0x10 != 0,
        first & 0x20 != 0,
    ))
}

fn take_byte(data: &[u8], position: &mut usize) -> Result<u8, ParseError> {
    let byte = data.get(*position).copied().ok_or_else(|| {
        ParseError::new(format!(
            "The PEC stitch data section ends unexpectedly at byte {position}."
        ))
    })?;
    *position += 1;
    Ok(byte)
}

fn signed_7(value: u8) -> i16 {
    if value > 0x3f {
        value as i16 - 0x80
    } else {
        value as i16
    }
}

fn signed_12(value: u16) -> i16 {
    let value = value & 0x0fff;
    if value > 0x07ff {
        value as i16 - 0x1000
    } else {
        value as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustitch::pes::{PecHeader, PesDesign, PesHeader};

    #[test]
    fn keeps_pec_x_y_axis_order() {
        let design = PesDesign {
            header: PesHeader {
                version: *b"0001",
                pec_offset: 0,
            },
            pec_header: PecHeader {
                label: String::new(),
                color_count: 1,
                color_indices: vec![0],
            },
            commands: vec![
                StitchCommand::Stitch { dx: 10, dy: 20 },
                StitchCommand::Stitch { dx: 0, dy: 5 },
            ],
        };

        let pattern = convert_design(&design, &design.commands).unwrap();

        assert_eq!(pattern.movements[0].to, PatternPoint { x: 10.0, y: 20.0 });
        assert_eq!(pattern.movements[1].to, PatternPoint { x: 10.0, y: 25.0 });
    }

    #[test]
    fn color_change_consumes_all_three_pec_bytes() {
        let data = [10, 20, 0xfe, 0xb0, 0x00, 3, 4, 0xff, 0x00];

        let commands = decode_pec_stitches(&data).unwrap();

        assert!(matches!(
            commands.as_slice(),
            [
                StitchCommand::Stitch { dx: 10, dy: 20 },
                StitchCommand::ColorChange,
                StitchCommand::Stitch { dx: 3, dy: 4 },
                StitchCommand::End
            ]
        ));
    }

    #[test]
    fn parses_jef_with_format_specific_decoder() {
        let mut data = vec![0_u8; 120];
        data[0..4].copy_from_slice(&120_u32.to_le_bytes());
        data[24..28].copy_from_slice(&1_u32.to_le_bytes());
        data[116..120].copy_from_slice(&0_i32.to_le_bytes());
        data.extend_from_slice(&[10, 20, 0x80, 0x10]);

        let pattern = RustitchEmbroideryParser
            .parse(Path::new("design.JEF"), &data)
            .unwrap();

        assert_eq!(pattern.stitch_count, 1);
        assert_eq!(pattern.movements[0].to, PatternPoint { x: 10.0, y: -20.0 });
    }

    #[test]
    fn parses_vp3_with_format_specific_decoder() {
        let mut data = b"%vsm%".to_vec();
        data.extend_from_slice(b"xxPP");
        data.extend_from_slice(&[0, 0]);
        data.extend_from_slice(&0_u16.to_be_bytes());
        data.extend_from_slice(&1_u16.to_be_bytes());

        data.extend_from_slice(&[0, 5, 0]);
        data.extend_from_slice(&46_u32.to_be_bytes());
        data.extend_from_slice(&0_i32.to_be_bytes());
        data.extend_from_slice(&0_i32.to_be_bytes());
        data.extend_from_slice(&[1, 0, 200, 100, 50, 0, 0, 0]);
        data.extend_from_slice(&[0, 0]);
        for _ in 0..3 {
            data.extend_from_slice(&0_u16.to_be_bytes());
        }
        data.extend_from_slice(&[0; 18]);
        data.extend_from_slice(&[10, 20, 0x80, 0x03]);

        let pattern = RustitchEmbroideryParser
            .parse(Path::new("design.vp3"), &data)
            .unwrap();

        assert_eq!(pattern.stitch_count, 1);
        assert_eq!(pattern.movements[0].to, PatternPoint { x: 10.0, y: 20.0 });
        assert_eq!(
            pattern.colors,
            vec![ColorRgb {
                r: 200,
                g: 100,
                b: 50
            }]
        );
    }
}
