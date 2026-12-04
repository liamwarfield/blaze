//! What Blaze's `CertificateFactory.getInstance("X.509").generateCertificates(stream)`
//! (`blaze_remote::authandtls::certificate_factory`) gives for each file of a directory, in the
//! format of `scripts/remote/cert-factory/CertFactoryProbe.java`: "<name>\tOK\t<count>" or
//! "<name>\tERR\t<class>\t<message>". Used by `scripts/remote/cert-factory-probe`.
//!
//! usage: blaze-remote-cert-factory <dir>

use blaze_remote::authandtls::certificate_factory::generate_certificates;

fn main() {
    let Some(dir) = std::env::args().nth(1).filter(|a| a != "help") else {
        eprintln!("usage: blaze-remote-cert-factory <dir>");
        std::process::exit(2);
    };
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("a readable directory")
        .map(|e| e.expect("a directory entry").path())
        .collect();
    files.sort();
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        let content = std::fs::read(&file).expect("a readable file");
        match generate_certificates(&content) {
            Ok(certs) => println!("{name}\tOK\t{}", certs.len()),
            Err(e) => println!(
                "{name}\tERR\t{}\t{}",
                e.class,
                e.message.replace('\n', "\\n").replace('\t', "\\t")
            ),
        }
    }
}
