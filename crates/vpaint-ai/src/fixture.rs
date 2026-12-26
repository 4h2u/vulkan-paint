//! Tiny embedded ONNX identity graph.
//!
//! This is a hand-built ModelProto, not a downloaded weight file. It exists so
//! tests can prove tensor-layout plumbing without linking ONNX Runtime. It is
//! not an inpainting model.

/// Parsed fields the smoke test cares about. Not a general ONNX loader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityFixture {
    pub ir_version: u64,
    pub producer: String,
    pub opset: u64,
    pub graph_name: String,
    pub op_type: String,
    pub input: String,
    pub output: String,
}

pub fn identity_onnx_fixture() -> Vec<u8> {
    let node = concat_bytes(&[
        proto_string(1, "x"),
        proto_string(2, "y"),
        proto_string(4, "Identity"),
    ]);
    let graph = concat_bytes(&[proto_bytes(1, &node), proto_string(2, "identity")]);
    let opset = proto_varint(2, 13);
    concat_bytes(&[
        proto_varint(1, 8),
        proto_string(2, "vpaint-ai"),
        proto_bytes(7, &graph),
        proto_bytes(8, &opset),
    ])
}

pub fn parse_identity_fixture(bytes: &[u8]) -> Result<IdentityFixture, String> {
    let mut ir_version = None;
    let mut producer = None;
    let mut graph = None;
    let mut opset_msg = None;
    let mut rest = bytes;
    while !rest.is_empty() {
        let (field, wire, next) = read_key(rest)?;
        rest = next;
        match wire {
            0 => {
                let (value, next) = read_varint(rest)?;
                rest = next;
                if field == 1 {
                    ir_version = Some(value);
                }
            }
            2 => {
                let (chunk, next) = read_bytes(rest)?;
                rest = next;
                match field {
                    2 => {
                        producer = Some(
                            String::from_utf8(chunk.to_vec())
                                .map_err(|_| "producer is not utf-8".to_owned())?,
                        );
                    }
                    7 => graph = Some(chunk),
                    8 => opset_msg = Some(chunk),
                    _ => {}
                }
            }
            _ => return Err(format!("unsupported protobuf wire type {wire}")),
        }
    }
    let graph = graph.ok_or("fixture has no graph")?;
    let (graph_name, op_type, input, output) = parse_graph(graph)?;
    let opset = parse_opset(opset_msg.ok_or("fixture has no opset")?)?;
    Ok(IdentityFixture {
        ir_version: ir_version.ok_or("fixture has no ir_version")?,
        producer: producer.ok_or("fixture has no producer")?,
        opset,
        graph_name,
        op_type,
        input,
        output,
    })
}

fn parse_graph(bytes: &[u8]) -> Result<(String, String, String, String), String> {
    let mut name = None;
    let mut node = None;
    let mut rest = bytes;
    while !rest.is_empty() {
        let (field, wire, next) = read_key(rest)?;
        rest = next;
        match wire {
            2 => {
                let (chunk, next) = read_bytes(rest)?;
                rest = next;
                if field == 1 {
                    node = Some(chunk);
                } else if field == 2 {
                    name = Some(
                        String::from_utf8(chunk.to_vec()).map_err(|_| "graph name".to_owned())?,
                    );
                }
            }
            0 => {
                let (_, next) = read_varint(rest)?;
                rest = next;
            }
            _ => return Err("bad graph wire type".to_owned()),
        }
    }
    let (op_type, input, output) = parse_node(node.ok_or("fixture graph has no node")?)?;
    Ok((
        name.ok_or("fixture graph has no name")?,
        op_type,
        input,
        output,
    ))
}

fn parse_node(bytes: &[u8]) -> Result<(String, String, String), String> {
    let mut input = None;
    let mut output = None;
    let mut op_type = None;
    let mut rest = bytes;
    while !rest.is_empty() {
        let (field, wire, next) = read_key(rest)?;
        rest = next;
        if wire != 2 {
            return Err("node field is not a string".to_owned());
        }
        let (chunk, next) = read_bytes(rest)?;
        rest = next;
        let text = String::from_utf8(chunk.to_vec()).map_err(|_| "node string".to_owned())?;
        match field {
            1 => input = Some(text),
            2 => output = Some(text),
            4 => op_type = Some(text),
            _ => {}
        }
    }
    Ok((
        op_type.ok_or("node has no op_type")?,
        input.ok_or("node has no input")?,
        output.ok_or("node has no output")?,
    ))
}

fn parse_opset(bytes: &[u8]) -> Result<u64, String> {
    let mut rest = bytes;
    while !rest.is_empty() {
        let (field, wire, next) = read_key(rest)?;
        rest = next;
        if wire == 0 {
            let (value, next) = read_varint(rest)?;
            rest = next;
            if field == 2 {
                return Ok(value);
            }
        } else if wire == 2 {
            let (_, next) = read_bytes(rest)?;
            rest = next;
        } else {
            return Err("bad opset wire type".to_owned());
        }
    }
    Err("opset has no version".to_owned())
}

fn proto_varint(field: u32, value: u64) -> Vec<u8> {
    let mut out = vec![key(field, 0)];
    write_varint(&mut out, value);
    out
}

fn proto_string(field: u32, text: &str) -> Vec<u8> {
    proto_bytes(field, text.as_bytes())
}

fn proto_bytes(field: u32, bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![key(field, 2)];
    write_varint(&mut out, bytes.len() as u64);
    out.extend_from_slice(bytes);
    out
}

fn key(field: u32, wire: u8) -> u8 {
    ((field << 3) | u32::from(wire)) as u8
}

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn concat_bytes(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.iter().flatten().copied().collect()
}

fn read_key(bytes: &[u8]) -> Result<(u32, u8, &[u8]), String> {
    let (key, rest) = read_varint(bytes)?;
    if key > u64::from(u32::MAX) {
        return Err("protobuf key too large".to_owned());
    }
    Ok(((key as u32) >> 3, (key as u8) & 0x07, rest))
}

fn read_varint(bytes: &[u8]) -> Result<(u64, &[u8]), String> {
    let mut value = 0u64;
    let mut shift = 0;
    for (index, byte) in bytes.iter().enumerate() {
        if shift >= 64 {
            return Err("varint overflow".to_owned());
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok((value, &bytes[index + 1..]));
        }
        shift += 7;
    }
    Err("truncated varint".to_owned())
}

fn read_bytes(bytes: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let (len, rest) = read_varint(bytes)?;
    let len = usize::try_from(len).map_err(|_| "length does not fit".to_owned())?;
    if rest.len() < len {
        return Err("truncated bytes".to_owned());
    }
    Ok((&rest[..len], &rest[len..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_is_a_local_identity_graph_and_stays_small() {
        let bytes = identity_onnx_fixture();
        assert!(
            bytes.len() < 256,
            "fixture grew into a weight file: {}",
            bytes.len()
        );
        assert!(!bytes.windows(4).any(|window| window == b"http"));
        let parsed = parse_identity_fixture(&bytes).unwrap();
        assert_eq!(
            parsed,
            IdentityFixture {
                ir_version: 8,
                producer: "vpaint-ai".to_owned(),
                opset: 13,
                graph_name: "identity".to_owned(),
                op_type: "Identity".to_owned(),
                input: "x".to_owned(),
                output: "y".to_owned(),
            }
        );
    }

    #[test]
    fn truncated_fixture_is_rejected() {
        assert!(parse_identity_fixture(&[0x08]).is_err());
    }
}
