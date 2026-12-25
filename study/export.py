"""Rubato to ONNX: the encoder of a 40 s window, the keys of its memory, one step of the decoder."""
import json, sys, time
from pathlib import Path
import numpy as np, torch, torch.nn as nn
from rubato import Rubato
from rubato import protocol as P
from rubato.audio import load_audio

ckpt, wav, out = sys.argv[1:]
out = Path(out); out.mkdir(exist_ok=True)
r = Rubato.load(ckpt, device="cpu")
m, NEG = r.model.requires_grad_(False), -10000.0
dec = m.transf_decoder
layers, nh = list(dec._decoder.layers), dec.n_heads
hd = layers[0].first_sub_layer.query_net.out_features // nh
sc = hd ** 0.25
print("layers", len(layers), "heads", nh, "config", r.cfg)
heads = lambda f, x: f(x).view(x.shape[0], -1, nh, hd).transpose(1, 2)
merge = lambda c, f: f(c.transpose(1, 2).reshape(c.shape[0], -1, nh * hd))

class Enc(nn.Module):
    def __init__(s): super().__init__(); s.e, s.p = m.encoder, m.encoder_decoder_proj
    def forward(s, feats, length):
        x, n = s.e(feats, length); x = s.p(x)
        mask = (torch.arange(x.shape[1])[None] < n[:, None]).float()
        x = x * mask.unsqueeze(-1)
        return (torch.stack([heads(l.second_sub_layer.key_net, x) / sc for l in layers]),
                torch.stack([heads(l.second_sub_layer.value_net, x) for l in layers]), ((1 - mask) * NEG)[:, None, None])

class Step(nn.Module):
    def __init__(s): super().__init__(); s.d, s.h = dec, m.log_softmax
    def forward(s, ids, pos, sk, sv, ck, cv, emask):
        h = s.d._embedding(ids, pos); ks, vs = [], []
        n = ids.shape[1]; past = sk.shape[3]
        causal = torch.triu(torch.ones(n, n), 1) * NEG
        full = torch.cat([torch.zeros(n, past), causal], 1)[None, None]
        for i, L in enumerate(s.d._decoder.layers):
            a, c, f = L.first_sub_layer, L.second_sub_layer, L.third_sub_layer
            x = L.layer_norm_1(h)
            k = torch.cat([sk[i], heads(a.key_net, x) / sc], 2); v = torch.cat([sv[i], heads(a.value_net, x)], 2)
            ks.append(k); vs.append(v)
            h = h + merge(torch.softmax(heads(a.query_net, x) / sc @ k.transpose(-1, -2) + full, -1) @ v, a.out_projection)
            x = L.layer_norm_2(h)
            h = h + merge(torch.softmax(heads(c.query_net, x) / sc @ ck[i].transpose(-1, -2) + emask, -1) @ cv[i], c.out_projection)
            h = h + f(L.layer_norm_3(h))
        return s.h(s.d._decoder.final_layer_norm(h[:, -1])).argmax(-1), torch.stack(ks), torch.stack(vs)

audio = load_audio(wav)
plan = P.plan_piece(len(audio), 40.0, 20.0, 0.0)
chunks, lens = P.chunk_audio(audio, plan, 40.0, 20.0)
prompt = [int(x) for x in r.prompts["score"]]
with torch.inference_mode():
    feats, fl = m.preprocessor.featurizer(torch.from_numpy(chunks[:1]), torch.tensor([int(lens[0])]))
feats, fl = feats.clone(), fl.clone()
print("feats", feats.shape, "length", fl)
torch.set_grad_enabled(False)
enc, step = Enc().eval(), Step().eval()
ck, cv, em = enc(feats, fl)
torch.onnx.export(enc, (feats, fl), str(out / "encoder.onnx"), input_names=["feats", "length"], output_names=["ck", "cv", "emask"], opset_version=17)
empty = torch.zeros(len(layers), 1, nh, 0, hd)
one = torch.zeros(len(layers), 1, nh, 3, hd)
torch.onnx.export(step, (torch.tensor([prompt]), torch.arange(len(prompt))[None], one, one, ck, cv, em), str(out / "decoder.onnx"),
                  input_names=["ids", "pos", "sk", "sv", "ck", "cv", "emask"], output_names=["next", "sk2", "sv2"], opset_version=17,
                  dynamic_axes={"ids": {1: "n"}, "pos": {1: "n"}, "sk": {3: "t"}, "sv": {3: "t"}, "sk2": {3: "u"}, "sv2": {3: "u"}})
from onnxruntime.quantization import quantize_dynamic, QuantType
for n in ("encoder", "decoder"):
    quantize_dynamic(str(out / f"{n}.onnx"), str(out / f"{n}.int8.onnx"), weight_type=QuantType.QUInt8, op_types_to_quantize=["MatMul", "Gather"])
feats.numpy().astype("<f4").tofile(out / "feats.bin")
ids = next(iter(r.transcribe([wav], mode="score")))["chunks"][0]["ids"]
(out / "want.txt").write_text(" ".join(map(str, map(int, ids))))
(out / "meta.txt").write_text(" ".join(map(str, [feats.shape[1], feats.shape[2], int(fl[0]), len(layers), nh, hd, r.eos, *prompt])))
for f in sorted(out.iterdir()): print(f.name, f.stat().st_size)
