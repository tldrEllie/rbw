use crate::prelude::*;

pub async fn getpin(
    askpass: &str,
    prompt: &str,
    desc: &str,
    err: Option<&str>,
    environment: &crate::protocol::Environment,
) -> Result<crate::locked::Password> {
    let combined = if let Some(err) = err {
        format!("{desc}\n{err}\n{prompt}")
    } else {
        format!("{desc}\n{prompt}")
    };

    let mut opts = tokio::process::Command::new(askpass);
    opts.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .arg(&combined);

    let env_vars = environment.env_vars();
    for env_var in &*crate::protocol::ENVIRONMENT_VARIABLES_OS {
        if let Some(val) = env_vars.get(env_var) {
            opts.env(env_var, val);
        } else {
            opts.env_remove(env_var);
        }
    }
    opts.envs(env_vars);

    let mut child = opts
        .spawn()
        .map_err(|source| Error::AskpassSpawn { source })?;

    let mut buf = crate::locked::Vec::new();
    buf.zero();
    // unwrap is safe because we specified stdout as piped in the command opts
    // above
    let len =
        read_askpass_output(buf.data_mut(), child.stdout.as_mut().unwrap())
            .await?;
    buf.truncate(len);

    let status = child
        .wait()
        .await
        .map_err(|source| Error::AskpassWait { source })?;

    if !status.success() || len == 0 {
        return Err(Error::AskpassCancelled);
    }

    Ok(crate::locked::Password::new(buf))
}

async fn read_askpass_output<R>(data: &mut [u8], mut r: R) -> Result<usize>
where
    R: tokio::io::AsyncRead + tokio::io::AsyncReadExt + Unpin + Send,
{
    let mut total = 0;
    loop {
        if total >= data.len() {
            return Err(Error::AskpassErrorMessage {
                error: "askpass output reached or exceeded maximum length"
                    .to_string(),
            });
        }
        let n = r
            .read(&mut data[total..])
            .await
            .map_err(|source| Error::AskpassReadOutput { source })?;
        if n == 0 {
            break;
        }
        total += n;
    }
    while total > 0 && (data[total - 1] == b'\n' || data[total - 1] == b'\r')
    {
        total -= 1;
    }

    Ok(total)
}

#[test]
fn test_read_askpass_output() {
    let good_inputs = &[
        (
            &b"super secret password\n"[..],
            &b"super secret password"[..],
        ),
        (
            &b"super secret password\r\n"[..],
            &b"super secret password"[..],
        ),
        (&b"super secret password"[..], &b"super secret password"[..]),
        (&b"pw\r"[..], &b"pw"[..]),
        (&b"multi\nline\n"[..], &b"multi\nline"[..]),
        (&b"\n"[..], &b""[..]),
        (&b""[..], &b""[..]),
    ];
    for (input, output) in good_inputs {
        let mut buf = [0; 64];
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let len =
                read_askpass_output(&mut buf, &input[..]).await.unwrap();
            assert_eq!(&buf[0..len], &output[..]);
        });
    }
}

#[test]
fn test_read_askpass_output_too_long() {
    let input = &b"this input is longer than the sixteen byte buffer"[..];
    let mut buf = [0; 16];
    let err = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(async { read_askpass_output(&mut buf, &input[..]).await })
        .unwrap_err();
    match err {
        Error::AskpassErrorMessage { error } => assert_eq!(
            error,
            "askpass output reached or exceeded maximum length"
        ),
        other => panic!("expected AskpassErrorMessage, got {other:?}"),
    }
}
