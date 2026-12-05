load("@rules_shell//shell:sh_test.bzl", "sh_test")
load("//certs:certs.bzl", "generated_certs")
load(":certs_analysis_test.bzl", "command_test", "files_test", "inputs_test")

generated_certs(
    name = "generated",
    spec = "fixtures/certs.spec",
    srcs = glob(["fixtures/**"], exclude = ["fixtures/*.spec"]),
    headers_name = "generated_headers",
    outs = [
        "ca_cert_info.h",
        "ca_cert_hash.h",
        "ca_cert.pem",
        "chain.pem",
        "bundle.p12",
        "unencrypted.p12",
        "revoked.crl.pem",
        "statuses.der",
        "ec_status.der",
        "ocsp_info.h",
        "trust-bundle.json",
        "leaf_cert_info.h",
        "leaf_cert_hash.h",
        "expired.pem",
        "expired_cert_info.h",
        "long.pem",
        "long_cert_info.h",
        "v1.pem",
        "ec_responder.pem",
        "mldsa_ca.pem",
        "mldsa_leaf.pem",
        "mldsa_revoked.crl.pem",
    ],
    year = 2030,
    testonly = True,
)

generated_certs(
    name = "serial_a",
    spec = "fixtures/serial.spec",
    srcs = glob(["fixtures/**"], exclude = ["fixtures/*.spec"]),
    outs = [
        "serial_ca.pem",
        "serial_leaf.pem",
    ],
    year = 2030,
    testonly = True,
)

generated_certs(
    name = "serial_b",
    spec = "fixtures/serial2.spec",
    srcs = glob(["fixtures/**"], exclude = ["fixtures/*.spec"]),
    outs = [
        "serial_ca_2.pem",
        "serial_leaf_2.pem",
    ],
    year = 2030,
    testonly = True,
)

generated_certs(
    name = "missing_output",
    spec = "fixtures/missing_output.spec",
    srcs = glob(["fixtures/**"], exclude = ["fixtures/*.spec"]),
    outs = ["not_created.pem"],
    year = 2030,
    testonly = True,
    tags = ["manual"],
)

generated_certs(
    name = "epoch",
    spec = "fixtures/serial.spec",
    srcs = glob(["fixtures/**"], exclude = ["fixtures/*.spec"]),
    outs = ["epoch_ca.pem", "epoch_leaf.pem"],
    tags = ["manual"],
)

generated_certs(
    name = "custom_year_file",
    spec = "fixtures/serial.spec",
    srcs = glob(["fixtures/**"], exclude = ["fixtures/*.spec"]),
    outs = ["custom_ca.pem", "custom_leaf.pem"],
    year_file = "custom_epoch_year.txt",
    tags = ["manual"],
)

sh_test(
    name = "certs_test",
    size = "small",
    srcs = ["certs_test.sh"],
    data = [
        ":generated",
        ":generated_headers",
        ":serial_a",
        ":serial_b",
        "fixtures/ca_key.pem",
        "@jq_toolchains//:resolved_toolchain",
    ],
    env = {"JQ_BIN": "$(rootpath @jq_toolchains//:resolved_toolchain)"},
)

sh_test(
    name = "failure_test",
    size = "small",
    srcs = ["failure_test.sh"],
    args = [
        "$(rootpath //certs:gen)",
        "$(rootpath fixtures/ca_key.pem)",
    ],
    data = [
        "//certs:gen",
    ] + glob(["fixtures/**"]),
)

command_test(
    name = "pinned_command_test",
    target_under_test = ":generated_gen",
    expected = '--year "2030"',
)

command_test(
    name = "output_validation_command_test",
    target_under_test = ":missing_output_gen",
    expected = "did not create declared output(s)",
)

# The year comes from a regular input rather than the (volatile) workspace status files, so
# the generator only reruns when the year, generator, spec or sources change.
command_test(
    name = "epoch_command_test",
    target_under_test = ":epoch_gen",
    expected = "cert_epoch",
)

inputs_test(
    name = "epoch_inputs_test",
    target_under_test = ":epoch_gen",
    expected = ["year"],
    forbidden = ["stable-status.txt", "volatile-status.txt"],
)

inputs_test(
    name = "pinned_inputs_test",
    target_under_test = ":generated_gen",
    forbidden = ["stable-status.txt", "volatile-status.txt", "year"],
)

inputs_test(
    name = "custom_year_file_inputs_test",
    target_under_test = ":custom_year_file_gen",
    expected = ["custom_epoch_year.txt"],
    forbidden = ["stable-status.txt", "volatile-status.txt", "year"],
)

sh_test(
    name = "epoch_year_test",
    size = "small",
    srcs = ["epoch_year_test.sh"],
    args = ["$(rootpath @cert_epoch//:year)"],
    data = ["@cert_epoch//:year"],
)

files_test(
    name = "runtime_filegroup_test",
    target_under_test = ":generated",
    expected = [
        "bundle.p12",
        "ca_cert.pem",
        "chain.pem",
        "ec_responder.pem",
        "ec_status.der",
        "expired.pem",
        "long.pem",
        "mldsa_ca.pem",
        "mldsa_leaf.pem",
        "mldsa_revoked.crl.pem",
        "revoked.crl.pem",
        "statuses.der",
        "trust-bundle.json",
        "unencrypted.p12",
        "v1.pem",
    ],
    forbidden_suffixes = [".h"],
)

files_test(
    name = "headers_filegroup_test",
    target_under_test = ":generated_headers",
    expected = [
        "ca_cert_hash.h",
        "ca_cert_info.h",
        "expired_cert_info.h",
        "leaf_cert_hash.h",
        "leaf_cert_info.h",
        "long_cert_info.h",
        "ocsp_info.h",
    ],
)
