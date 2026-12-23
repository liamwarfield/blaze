//! Ports of `StdoutInfoItemHandlerTest.testStdOutputItemHandlerCreation` and of
//! `RemoteRequestedInfoItemHandlerTest`: they need a command environment, made here as Java's
//! `runtimeWrapper.newCommand()` makes it (`blaze_runtime::testing::new_command`). The other two
//! `StdoutInfoItemHandlerTest` methods are in `commands/info/info_item_handler.rs`.

use std::any::Any;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_optdefs::command::info_item_handler::InfoItemOutputType;
use blaze_protos::command_server::{InfoItem, InfoResponse, PathToReplace, path_to_replace};
use blaze_runtime::command_environment::CommandEnvironment;
use blaze_runtime::commands::info::info_item_handler::{
    InfoItemHandler, InfoItemHandlerFactory, InfoItemHandlerFactoryImpl,
    RemoteRequestedInfoItemHandler, StdoutInfoItemHandler,
};
use blaze_runtime::testing::new_command;
use prost::Message as _;

/// `runtimeWrapper.newCommand()`: a `build` command environment.
fn new_build_command(t: &BuildIntegrationTestCase) -> CommandEnvironment {
    new_command(t.get_runtime(), "build", &[])
}

/// `assertThat(infoItemHandler).isInstanceOf(T.class)`.
fn is_instance_of<T: 'static>(info_item_handler: &dyn InfoItemHandler) -> bool {
    let any: &dyn Any = info_item_handler;
    any.downcast_ref::<T>().is_some()
}

mod stdout_info_item_handler_test {
    use super::*;

    // Java: src/test/java/com/google/devtools/build/lib/runtime/commands/info/StdoutInfoItemHandlerTest.java:31 StdoutInfoItemHandlerTest.testStdOutputItemHandlerCreation
    // PORT: Java hands the factory a mocked CommandEnvironment; here it is a command environment
    // of the integration test case's runtime.
    #[test]
    fn test_std_output_item_handler_creation() {
        let t = BuildIntegrationTestCase::new();
        let env = new_build_command(&t);
        let info_item_handler = InfoItemHandlerFactoryImpl.create(
            &env,
            InfoItemOutputType::STDOUT,
            /* print_keys= */ true,
        );
        assert!(is_instance_of::<StdoutInfoItemHandler>(&*info_item_handler));
    }
}

mod remote_requested_info_item_handler_test {
    use super::*;

    /// `bytes(s)` (PathToReplaceUtils.bytes): the string's ISO-8859-1 bytes.
    fn bytes(string: &str) -> Vec<u8> {
        blaze_util::string_encoding::latin1_encode_lossy(string).into_owned()
    }

    /// `env.getResponseExtensions()` has one element, an `InfoResponse`; unpacked.
    fn sole_info_response(env: &CommandEnvironment) -> InfoResponse {
        let response_extensions = env.get_response_extensions();
        assert_eq!(response_extensions.len(), 1);
        // getResponseExtensions().get(0).is(InfoResponse.class)
        assert_eq!(
            response_extensions[0].type_url,
            "type.googleapis.com/command_server.InfoResponse"
        );
        InfoResponse::decode(response_extensions[0].value.as_slice()).unwrap()
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/commands/info/RemoteRequestedInfoItemHandlerTest.java:108 RemoteRequestedInfoItemHandlerTest.assertPathsToReplaceContainsExpectedItems
    fn assert_paths_to_replace_contains_expected_items(
        info_response: &InfoResponse,
        env: &CommandEnvironment,
    ) {
        let workspace = env.get_workspace().unwrap().get_path_string();
        // containsAtLeast
        for expected in [
            PathToReplace {
                r#type: path_to_replace::Type::OutputBase as i32,
                value: bytes(env.get_output_base().get_path_string()),
            },
            PathToReplace {
                r#type: path_to_replace::Type::BuildWorkingDirectory as i32,
                value: bytes(workspace),
            },
            PathToReplace {
                r#type: path_to_replace::Type::BuildWorkspaceDirectory as i32,
                value: bytes(workspace),
            },
        ] {
            assert!(
                info_response.path_to_replace.contains(&expected),
                "{:?} not in {:?}",
                expected,
                info_response.path_to_replace
            );
        }
    }

    fn info_item(key: &str, value: &str) -> InfoItem {
        InfoItem {
            key: key.to_owned(),
            value: value.as_bytes().to_vec(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/commands/info/RemoteRequestedInfoItemHandlerTest.java:35 RemoteRequestedInfoItemHandlerTest.testRemoteRequestedInfoItemHandlerCreation
    #[test]
    fn test_remote_requested_info_item_handler_creation() {
        let t = BuildIntegrationTestCase::new();
        let info_item_handler = InfoItemHandlerFactoryImpl.create(
            &new_build_command(&t),
            InfoItemOutputType::RESPONSE_PROTO,
            /* print_keys= */ true,
        );
        assert!(is_instance_of::<RemoteRequestedInfoItemHandler>(
            &*info_item_handler
        ));
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/commands/info/RemoteRequestedInfoItemHandlerTest.java:46 RemoteRequestedInfoItemHandlerTest.testRemoteRequestedInfoItemHandler_noExtensionIfNothingAdded
    #[test]
    fn test_remote_requested_info_item_handler_no_extension_if_nothing_added() {
        let t = BuildIntegrationTestCase::new();
        let env = new_build_command(&t);
        {
            let mut unused = RemoteRequestedInfoItemHandler::new(&env, /* print_keys= */ true);
            // Nothing is added to remoteRequestedInfoItemHandler.
            unused.close().unwrap();
        }

        let info_response = sole_info_response(&env);
        assert_paths_to_replace_contains_expected_items(&info_response, &env);
        assert!(info_response.info_item.is_empty());
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/commands/info/RemoteRequestedInfoItemHandlerTest.java:62 RemoteRequestedInfoItemHandlerTest.testRemoteRequestedInfoItemHandler_addOneItemWithoutPrintKey
    #[test]
    fn test_remote_requested_info_item_handler_add_one_item_without_print_key() {
        let t = BuildIntegrationTestCase::new();
        let env = new_build_command(&t);
        {
            let mut remote_requested_info_item_handler =
                RemoteRequestedInfoItemHandler::new(&env, /* print_keys= */ false);
            remote_requested_info_item_handler
                .add_info_item("foo", b"value-foo\n")
                .unwrap();
            remote_requested_info_item_handler.close().unwrap();
        }

        let info_response = sole_info_response(&env);
        assert_paths_to_replace_contains_expected_items(&info_response, &env);
        assert_eq!(
            info_response.info_item,
            vec![info_item("foo", "value-foo\n")]
        );
        assert!(!info_response.print_keys);
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/commands/info/RemoteRequestedInfoItemHandlerTest.java:83 RemoteRequestedInfoItemHandlerTest.testRemoteRequestedInfoItemHandler_addTwoItems
    #[test]
    fn test_remote_requested_info_item_handler_add_two_items() {
        let t = BuildIntegrationTestCase::new();
        let env = new_build_command(&t);
        {
            let mut remote_requested_info_item_handler =
                RemoteRequestedInfoItemHandler::new(&env, /* print_keys= */ true);
            remote_requested_info_item_handler
                .add_info_item("foo", b"value-foo\n")
                .unwrap();
            remote_requested_info_item_handler
                .add_info_item("bar", b"value-bar\n")
                .unwrap();
            remote_requested_info_item_handler.close().unwrap();
        }

        let info_response = sole_info_response(&env);
        assert_paths_to_replace_contains_expected_items(&info_response, &env);
        // containsExactly (in any order).
        assert_eq!(info_response.info_item.len(), 2);
        assert!(
            info_response
                .info_item
                .contains(&info_item("foo", "value-foo\n"))
        );
        assert!(
            info_response
                .info_item
                .contains(&info_item("bar", "value-bar\n"))
        );
        assert!(info_response.print_keys);
    }
}
