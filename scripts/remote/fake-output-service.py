#!/usr/bin/env python3
"""A fake BazelOutputService (src/main/protobuf/bazel_output_service.proto) that logs every
request, for comparing the request sequences of the oracle and Blaze with
--experimental_remote_output_service.

usage: scripts/remote/fake-output-service.py --port=<port> --state=<dir> --cas=<worker cas dir>
                                             --log=<file>
       scripts/remote/fake-output-service.py help

The service keeps one output path per output base id under <state>/<output_base_id>/out and
answers StartBuild with its path: relative (<output_base_id>/out) when the request's
output_path_prefix is set (it must be <state>), else absolute; and,
once a build of that output base was finalized, with initial_output_path_contents carrying the
build id of the last FinalizeBuild. StageArtifacts writes each staged file from the remote
worker's on-disk CAS (<cas>/cas/<hash[:2]>/<hash>, `scripts/remote/worker`) into the output path
(read-only, as Bazel leaves its outputs); a missing blob is NOT_FOUND for that artifact.
BatchStat lstat's the paths in the output path: a regular file is answered with its SHA-256
digest, a symlink with its target, a directory as one, a missing path without a stat. Clean
deletes the output base's state. FinalizeArtifacts and FinalizeBuild are recorded.

Each request is appended to the log as one JSON line {"method": ..., "request": ...} (the
request as protobuf JSON with its Any fields unpacked), in the order the server received them.
The descriptors are compiled with protoc from crates/blaze_protos/proto into <state>/bos.desc.
"""

import argparse
import hashlib
import json
import os
import shutil
import stat
import subprocess
import sys
import threading
from concurrent import futures

import grpc
from google.protobuf import descriptor_pb2, descriptor_pool, json_format, message_factory
from google.protobuf import any_pb2, duration_pb2, timestamp_pb2, wrappers_pb2, empty_pb2
from google.protobuf import struct_pb2, field_mask_pb2

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PROTO_ROOT = os.path.join(REPO, "crates/blaze_protos/proto")
SERVICE = "bazel_output_service.BazelOutputService"


def compile_descriptors(state):
    """protoc the two protos against the well-known types of the Python protobuf package."""
    wkt = descriptor_pb2.FileDescriptorSet()
    for module in [descriptor_pb2, any_pb2, duration_pb2, timestamp_pb2, wrappers_pb2,
                   empty_pb2, struct_pb2, field_mask_pb2]:
        module.DESCRIPTOR.CopyToProto(wkt.file.add())
    wkt_path = os.path.join(state, "wkt.desc")
    with open(wkt_path, "wb") as f:
        f.write(wkt.SerializeToString())
    out = os.path.join(state, "bos.desc")
    subprocess.run(
        ["protoc", "-I", ".", "-I", "src/main/protobuf", "--descriptor_set_in=" + wkt_path,
         "--include_imports", "--descriptor_set_out=" + out,
         "src/main/protobuf/bazel_output_service.proto",
         "src/main/protobuf/bazel_output_service_rev2.proto"],
        cwd=PROTO_ROOT, check=True)
    fds = descriptor_pb2.FileDescriptorSet()
    with open(out, "rb") as f:
        fds.ParseFromString(f.read())
    pool = descriptor_pool.DescriptorPool()
    for file in fds.file:
        pool.Add(file)
    return pool


class Fake:
    def __init__(self, pool, state, cas, log):
        self.pool = pool
        self.state = state
        self.cas = cas
        self.log_path = log
        self.lock = threading.Lock()
        self.cls = lambda name: message_factory.GetMessageClass(pool.FindMessageTypeByName(name))
        # build id -> output base id, and the last finalized build id per output base id.
        self.builds = {}
        self.last_finalized = {}

    def log(self, method, request):
        line = json.dumps({
            "method": method,
            "request": json_format.MessageToDict(request, descriptor_pool=self.pool,
                                                 preserving_proto_field_name=True),
        }, sort_keys=True)
        with self.lock:
            with open(self.log_path, "a") as f:
                f.write(line + "\n")

    def output_path(self, output_base_id):
        return os.path.join(self.state, output_base_id, "out")

    def output_path_of_build(self, build_id):
        return self.output_path(self.builds[build_id])

    def locator_digest(self, any_message):
        locator = self.cls("bazel_output_service_rev2.FileArtifactLocator")()
        locator.ParseFromString(any_message.value)
        return locator.digest

    def file_locator(self, data):
        locator = self.cls("bazel_output_service_rev2.FileArtifactLocator")()
        locator.digest.hash = hashlib.sha256(data).hexdigest()
        locator.digest.size_bytes = len(data)
        packed = self.cls("google.protobuf.Any")()
        packed.type_url = "type.googleapis.com/bazel_output_service_rev2.FileArtifactLocator"
        packed.value = locator.SerializeToString()
        return packed

    def Clean(self, request, context):
        self.log("Clean", request)
        base = os.path.join(self.state, request.output_base_id)
        if os.path.isdir(base):
            for root, dirs, _ in os.walk(base):
                for d in dirs:
                    os.chmod(os.path.join(root, d), 0o755)
            shutil.rmtree(base)
        self.last_finalized.pop(request.output_base_id, None)
        return self.cls("bazel_output_service.CleanResponse")()

    def StartBuild(self, request, context):
        self.log("StartBuild", request)
        if request.output_path_prefix and \
                os.path.realpath(request.output_path_prefix) != os.path.realpath(self.state):
            context.abort(grpc.StatusCode.INVALID_ARGUMENT,
                          "the fake serves the output path prefix --state only")
        self.builds[request.build_id] = request.output_base_id
        out = self.output_path(request.output_base_id)
        os.makedirs(out, exist_ok=True)
        response = self.cls("bazel_output_service.StartBuildResponse")()
        # Relative to the prefix when there is one, else absolute.
        response.output_path_suffix = (os.path.relpath(out, self.state)
                                       if request.output_path_prefix else out)
        last = self.last_finalized.get(request.output_base_id)
        if last is not None:
            response.initial_output_path_contents.build_id = last
        return response

    def StageArtifacts(self, request, context):
        self.log("StageArtifacts", request)
        out = self.output_path_of_build(request.build_id)
        response = self.cls("bazel_output_service.StageArtifactsResponse")()
        for artifact in request.artifacts:
            digest = self.locator_digest(artifact.locator)
            blob = os.path.join(self.cas, "cas", digest.hash[:2], digest.hash)
            r = response.responses.add()
            if digest.size_bytes == 0:
                data = b""
            elif os.path.exists(blob):
                with open(blob, "rb") as f:
                    data = f.read()
            else:
                r.status.code = grpc.StatusCode.NOT_FOUND.value[0]
                r.status.message = "missing blob " + digest.hash
                continue
            path = os.path.join(out, artifact.path)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            if os.path.lexists(path):
                os.chmod(path, 0o644)
                os.unlink(path)
            with open(path, "wb") as f:
                f.write(data)
            os.chmod(path, 0o555)
        return response

    def FinalizeArtifacts(self, request, context):
        self.log("FinalizeArtifacts", request)
        return self.cls("bazel_output_service.FinalizeArtifactsResponse")()

    def FinalizeBuild(self, request, context):
        self.log("FinalizeBuild", request)
        output_base_id = self.builds.get(request.build_id)
        if output_base_id is not None:
            self.last_finalized[output_base_id] = request.build_id
        return self.cls("bazel_output_service.FinalizeBuildResponse")()

    def BatchStat(self, request, context):
        self.log("BatchStat", request)
        out = self.output_path_of_build(request.build_id)
        response = self.cls("bazel_output_service.BatchStatResponse")()
        for p in request.paths:
            r = response.responses.add()
            path = os.path.join(out, p)
            try:
                st = os.lstat(path)
            except FileNotFoundError:
                continue
            if stat.S_ISLNK(st.st_mode):
                r.stat.symlink.target = os.readlink(path)
            elif stat.S_ISDIR(st.st_mode):
                r.stat.directory.SetInParent()
            elif stat.S_ISREG(st.st_mode):
                with open(path, "rb") as f:
                    r.stat.file.locator.CopyFrom(self.file_locator(f.read()))
        return response


def main():
    if len(sys.argv) > 1 and sys.argv[1] in ("help", "--help"):
        print(__doc__)
        return
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--state", required=True)
    parser.add_argument("--cas", required=True)
    parser.add_argument("--log", required=True)
    args = parser.parse_args()
    os.makedirs(args.state, exist_ok=True)
    pool = compile_descriptors(args.state)
    fake = Fake(pool, args.state, args.cas, args.log)
    handlers = {}
    for name in ["Clean", "StartBuild", "StageArtifacts", "FinalizeArtifacts", "FinalizeBuild",
                 "BatchStat"]:
        method = pool.FindServiceByName(SERVICE).FindMethodByName(name)
        request_class = message_factory.GetMessageClass(method.input_type)
        handlers[name] = grpc.unary_unary_rpc_method_handler(
            getattr(fake, name),
            request_deserializer=request_class.FromString,
            response_serializer=lambda m: m.SerializeToString())
    server = grpc.server(futures.ThreadPoolExecutor(max_workers=8))
    server.add_generic_rpc_handlers((grpc.method_handlers_generic_handler(SERVICE, handlers),))
    server.add_insecure_port("127.0.0.1:%d" % args.port)
    server.start()
    print("fake output service listening on 127.0.0.1:%d" % args.port, flush=True)
    server.wait_for_termination()


if __name__ == "__main__":
    main()
