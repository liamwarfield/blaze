// Records what protobuf-java (as linked into Bazel 9.3.2's A-server.jar) throws when three
// FieldDescriptor accessors are called on a field they do not apply to, for
// crates/blaze_protos/src/descriptors.rs. See `record help`.
//
// The fields used are google.protobuf.DoubleValue.value and
// build.bazel.remote.execution.v2.Command.EnvironmentVariable.name (a field of a nested message),
// both also in crates/blaze_protos's descriptor pool: plain scalar fields, so neither is an
// extension, of message type or of enum type. A "# field" line names each field, then one line
// per call:
//   <accessor> TAB <class of what was thrown, or "returned"> TAB <getMessage(), or the result>
import build.bazel.remote.execution.v2.Command;
import com.google.protobuf.Descriptors.FieldDescriptor;
import com.google.protobuf.DoubleValue;
import java.util.function.Function;

public class ProtobufDescriptorErrors {
  static void call(String accessor, FieldDescriptor field, Function<FieldDescriptor, Object> f) {
    String line;
    try {
      line = accessor + "\treturned\t" + f.apply(field);
    } catch (RuntimeException e) {
      line = accessor + "\t" + e.getClass().getName() + "\t" + e.getMessage();
    }
    System.out.println(line);
  }

  public static void main(String[] args) {
    record(DoubleValue.getDescriptor().findFieldByName("value"));
    record(Command.EnvironmentVariable.getDescriptor().findFieldByName("name"));
  }

  static void record(FieldDescriptor field) {
    System.out.println(
        "# field\t"
            + field.getFullName()
            + "\textension="
            + field.isExtension()
            + "\ttype="
            + field.getType());
    call("getExtensionScope", field, FieldDescriptor::getExtensionScope);
    call("getMessageType", field, FieldDescriptor::getMessageType);
    call("getEnumType", field, FieldDescriptor::getEnumType);
  }
}
