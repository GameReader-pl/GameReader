#!/usr/bin/env python3
"""Slice a PP-OCR recogniser's final classifier to a smaller keep set.

Developer tooling for bin/convert-ocr-models.ps1. Requires onnx and numpy
(``pip install onnx numpy``); the app build never runs this.

The recogniser emits ``[N, T, C]`` with the CTC blank at 0, the dictionary at
``1..len(dict)``, and the appended space at the last index. The final layer is a
MatMul into a bias Add followed by Softmax. This tool gathers the chosen
classes' weight columns and bias entries, rewrites the annotated output width,
and writes a keys file containing the kept dictionary entries in their original
order. The engine inserts the blank at 0 and the space at the end itself, so the
new class count is ``len(keys) + 2``.
"""

from __future__ import annotations

import argparse
import glob
import os
import string

import numpy as np
import onnx
from onnx import numpy_helper

WHITESPACE = set(" \t\r\n")
ASCII_PRINTABLE = set(string.ascii_letters + string.digits + string.punctuation)


def read_entries(path: str) -> list[str]:
    with open(path, encoding="utf-8") as handle:
        text = handle.read().replace("\r\n", "\n").replace("\r", "\n")
    entries = text.split("\n")
    if entries and entries[-1] == "":
        entries.pop()
    return entries


def producers(graph: onnx.GraphProto) -> dict[str, onnx.NodeProto]:
    by_output = {}
    for node in graph.node:
        for output in node.output:
            by_output[output] = node
    return by_output


def resolve(by_output, name):
    for _ in range(32):
        node = by_output.get(name)
        if node is None or node.op_type != "Identity":
            return name, node
        if not node.input:
            raise SystemExit(f"Identity node {node.name!r} has no input")
        name = node.input[0]
    raise SystemExit("identity chain is too long")


def find_head(graph):
    graph_outputs = {output.name for output in graph.output}
    softmax = next(
        (
            node
            for node in graph.node
            if node.op_type == "Softmax"
            and any(output in graph_outputs for output in node.output)
        ),
        None,
    )
    if softmax is None:
        raise SystemExit("no Softmax feeds a graph output")

    by_output = producers(graph)
    source_name, source = resolve(by_output, softmax.input[0])
    if source is not None and source.op_type == "Gemm":
        if len(source.input) < 3:
            raise SystemExit("the final Gemm has no bias input")
        return source, source.input[1], source.input[2]
    if source is None or source.op_type != "Add":
        found = source.op_type if source is not None else "a graph input"
        raise SystemExit(f"Softmax input {source_name!r} is produced by {found}")

    matmul = None
    bias_name = None
    for name in source.input:
        _, node = resolve(by_output, name)
        if node is not None and node.op_type in ("MatMul", "Gemm"):
            matmul = node
        elif node is None:
            bias_name = name
    if matmul is None:
        raise SystemExit("the final Add has no MatMul/Gemm input")
    if bias_name is None and matmul.op_type == "Gemm" and len(matmul.input) >= 3:
        bias_name = matmul.input[2]
    if bias_name is None:
        raise SystemExit("the final classifier has no bias")
    if len(matmul.input) < 2:
        raise SystemExit(f"the final {matmul.op_type} has no weight input")
    return matmul, matmul.input[1], bias_name


def initializer(graph, name):
    for init in graph.initializer:
        if init.name == name:
            return init
    raise SystemExit(f"initializer {name!r} not found; final weights must be embedded")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--onnx", required=True)
    parser.add_argument("--full-keys", required=True)
    parser.add_argument("--keep-keys", required=True)
    parser.add_argument("--out-onnx", required=True)
    parser.add_argument("--out-keys", required=True)
    parser.add_argument("--corpus", help="directory with **/*.txt ground truth")
    parser.add_argument("--required-letters", default="")
    parser.add_argument("--optional-punctuation", default="")
    args = parser.parse_args()

    full_keys = read_entries(args.full_keys)
    keep_keys = read_entries(args.keep_keys)
    dict_index = {entry: index for index, entry in enumerate(full_keys)}
    if len(dict_index) != len(full_keys):
        raise SystemExit("the full dictionary contains duplicate entries")

    model = onnx.load(args.onnx)
    graph = model.graph
    _, weight_name, bias_name = find_head(graph)
    weight_init = initializer(graph, weight_name)
    bias_init = initializer(graph, bias_name)
    weight = numpy_helper.to_array(weight_init)
    bias = numpy_helper.to_array(bias_init)
    if weight.ndim != 2:
        raise SystemExit(f"final weight has shape {weight.shape}, expected 2-D")
    full_classes = int(weight.shape[1])
    if bias.shape != (full_classes,):
        raise SystemExit(f"final bias has shape {bias.shape}, expected ({full_classes},)")
    if full_classes != len(full_keys) + 2:
        raise SystemExit(
            f"model has {full_classes} classes, but {len(full_keys)} dictionary "
            f"entries plus blank and space imply {len(full_keys) + 2}"
        )

    kept = []
    seen = set()
    for entry in keep_keys:
        index = dict_index.get(entry)
        if index is None:
            raise SystemExit(f"keep entry {ascii(entry)} is not in the full dictionary")
        if index in seen:
            raise SystemExit(f"keep entry {ascii(entry)} is duplicated")
        seen.add(index)
        kept.append((index, entry))
    kept.sort()
    if len(kept) >= len(full_keys):
        raise SystemExit(
            "the keep set is not smaller than the full dictionary; pass -KeepSet "
            "with the Latin set to convert-ocr-models.ps1"
        )

    keep_chars = {entry for _, entry in kept}
    required = ASCII_PRINTABLE | set(args.required_letters)
    missing_required = sorted(required - keep_chars)
    if missing_required:
        raise SystemExit(
            "the keep set is missing required subtitle characters: "
            + " ".join(ascii(ch) for ch in missing_required)
        )
    dropped_punctuation = sorted(
        ch
        for ch in set(args.optional_punctuation)
        if ch not in keep_chars and ch in dict_index
    )
    if dropped_punctuation:
        print(
            "warning: optional punctuation not kept: "
            + " ".join(ascii(ch) for ch in dropped_punctuation)
        )

    if args.corpus:
        uncovered = {}
        for path in glob.glob(os.path.join(args.corpus, "**", "*.txt"), recursive=True):
            with open(path, encoding="utf-8") as handle:
                for ch in handle.read():
                    if ch in WHITESPACE or ch in keep_chars or ch not in dict_index:
                        continue
                    uncovered.setdefault(ch, []).append(os.path.relpath(path, args.corpus))
        if uncovered:
            for ch, files in sorted(uncovered.items()):
                print(f"uncovered {ascii(ch)}: {', '.join(files[:3])}")
            raise SystemExit(
                "the keep set drops characters present in the corpus and the full dictionary"
            )

    class_indices = [0] + [index + 1 for index, _ in kept] + [full_classes - 1]
    sliced_weight = np.take(weight, class_indices, axis=1)
    sliced_bias = np.take(bias, class_indices, axis=0)
    classes = len(class_indices)
    weight_init.CopyFrom(numpy_helper.from_array(sliced_weight, weight_init.name))
    bias_init.CopyFrom(numpy_helper.from_array(sliced_bias, bias_init.name))

    for value in list(graph.value_info) + list(graph.output):
        tensor = value.type.tensor_type
        if not tensor.HasField("shape"):
            continue
        dims = tensor.shape.dim
        if len(dims) == 3 and dims[2].dim_value == full_classes:
            dims[2].dim_value = classes

    onnx.checker.check_model(model)
    onnx.save(model, args.out_onnx)

    with open(args.out_keys, "w", encoding="utf-8", newline="\n") as handle:
        handle.write("\n".join(entry for _, entry in kept))
        handle.write("\n")

    print(
        f"kept {len(kept)} of {len(full_keys)} entries; "
        f"{full_classes} -> {classes} classes; wrote {args.out_keys}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
