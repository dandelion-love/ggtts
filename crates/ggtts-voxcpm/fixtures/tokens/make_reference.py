import json, sys, glob
from transformers import LlamaTokenizerFast
from voxcpm.model.utils import mask_multichar_chinese_tokens
snap, texts_json, out_txt, out_ids = sys.argv[1:5]
tok = mask_multichar_chinese_tokens(LlamaTokenizerFast.from_pretrained(snap))
texts = [t["text"] for t in json.load(open(texts_json, encoding="utf-8"))]
texts += [
    "Hello world, this is a test of the tokenizer.",
    "The quick brown fox jumps over 13 lazy dogs in 2026!",
    "(粤语)今日天氣好好，我哋去飲茶啦。",
    "我今日去咗 Central 買咗部 iPhone 16，用咗 $8,999。",
    "  leading and  double  spaces ",
    "café naïve résumé – “quoted” … ½ ± ×",
    "😀 emoji and 𠮷野家 rare ideographs 龘 㗎 嘅 咁 啲 嗰",
    "中文English混合text沒有空格",
    "1234567890 3.14159 -42 1e10",
    "Ünïcödé ßtraße Ελληνικά русский язык 日本語のテキスト 한국어",
    "a",
    "",
    "。。。。。。，，！？；：「」『』（）",
    "tab\there <s> </s> <|im_end|> <unk>",
]
open(out_txt, "w", encoding="utf-8", newline="\n").write("\n".join(texts) + "\n")
with open(out_ids, "w", encoding="utf-8", newline="\n") as f:
    for t in texts:
        f.write(json.dumps(tok(t)) + "\n")
print(len(texts), "texts")
