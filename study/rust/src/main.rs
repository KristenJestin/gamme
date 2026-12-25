//! One 40 s window of Rubato, from Rust, through ONNX Runtime: the same tokens as from Python?
use ort::{inputs, session::Session, value::Tensor};
use std::{fs, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args().nth(1).unwrap();
    let kind = std::env::args().nth(2).unwrap_or_default();
    let read = |name: &str| fs::read_to_string(format!("{dir}/{name}")).unwrap();
    let meta: Vec<i64> = read("meta.txt").split(' ').map(|n| n.parse().unwrap()).collect();
    let want: Vec<i64> = read("want.txt").split(' ').map(|n| n.parse().unwrap()).collect();
    let feats: Vec<f32> = fs::read(format!("{dir}/feats.bin"))?
        .chunks(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    let open = |name: &str| -> ort::Result<Session> {
        Session::builder()?.with_intra_threads(4)?.commit_from_file(format!("{dir}/{name}{kind}.onnx"))
    };
    let start = Instant::now();
    let (mut encoder, mut decoder) = (open("encoder")?, open("decoder")?);
    println!("loaded in {:.2?}", start.elapsed());
    let start = Instant::now();
    let mut memory = encoder.run(inputs![
        "feats" => Tensor::from_array(([1, meta[0], meta[1]], feats))?,
        "length" => Tensor::from_array(([1i64], vec![meta[2]]))?,
    ])?;
    println!("encoded in {:.2?}", start.elapsed());
    let (ck, cv, mask) = (memory.remove("ck").unwrap(), memory.remove("cv").unwrap(), memory.remove("emask").unwrap());
    let prompt = meta[7..].to_vec();
    let empty = || Tensor::<f32>::new(&ort::memory::Allocator::default(), [meta[3], 1, meta[4], 0, meta[5]]);
    let (mut sk, mut sv) = (empty()?.into_dyn(), empty()?.into_dyn());
    let (mut ids, mut at, mut got) = (prompt, 0i64, Vec::new());
    let start = Instant::now();
    while got.len() < want.len() {
        let n = ids.len() as i64;
        let mut out = decoder.run(inputs![
            "ids" => Tensor::from_array(([1, n], ids))?,
            "pos" => Tensor::from_array(([1, n], (at..at + n).collect::<Vec<i64>>()))?,
            "sk" => sk, "sv" => sv, "ck" => &ck, "cv" => &cv, "emask" => &mask,
        ])?;
        at += n;
        let next = out["next"].try_extract_tensor::<i64>()?.1[0];
        if next == meta[6] {
            break;
        }
        got.push(next);
        ids = vec![next];
        (sk, sv) = (out.remove("sk2").unwrap(), out.remove("sv2").unwrap());
    }
    let same = got.iter().zip(&want).take_while(|(a, b)| a == b).count();
    println!("{} tokens in {:.2?}; the first {same} of {} as in Python", got.len(), start.elapsed(), want.len());
    let status = fs::read_to_string("/proc/self/status")?;
    println!("{}", status.lines().find(|l| l.starts_with("VmHWM")).unwrap());
    Ok(())
}
