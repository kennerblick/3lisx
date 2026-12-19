use std::{
    io::{self, ErrorKind},
    pin::Pin,
    task::{Context, Poll, ready},
};

use tokio::io::{AsyncRead, ReadBuf};

const VERSION: u8 = 1;
/// Each connection has a single request.
const REQUEST: u16 = 1;
const HEADER: usize = 8;

const BEGIN_REQUEST: u8 = 1;
const END_REQUEST: u8 = 3;
const PARAMS: u8 = 4;
const STDIN: u8 = 5;
const STDOUT: u8 = 6;
const STDERR: u8 = 7;

/// The role "responder", and no flag, so the server closes the connection at the end.
const RESPONDER: [u8; 8] = [0, 1, 0, 0, 0, 0, 0, 0];

/// The beginning of a request with all its parameters.
pub fn start_request(params: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(params.len() + 4 * HEADER);
    write(&mut output, BEGIN_REQUEST, &RESPONDER);
    write(&mut output, PARAMS, params);
    end(&mut output, PARAMS);
    output
}

pub fn body_part(data: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(data.len() + HEADER);
    write(&mut output, STDIN, data);
    output
}

pub fn end_of_body() -> Vec<u8> {
    let mut output = Vec::new();
    end(&mut output, STDIN);
    output
}

/// Nothing for empty content, because that would be the end of the stream.
fn write(output: &mut Vec<u8>, kind: u8, content: &[u8]) {
    for part in content.chunks(usize::from(u16::MAX)) {
        header(output, kind, u16::try_from(part.len()).unwrap_or(u16::MAX));
        output.extend_from_slice(part);
    }
}

fn end(output: &mut Vec<u8>, kind: u8) {
    header(output, kind, 0);
}

fn header(output: &mut Vec<u8>, kind: u8, length: u16) {
    output.extend([VERSION, kind]);
    output.extend(REQUEST.to_be_bytes());
    output.extend(length.to_be_bytes());
    output.extend([0, 0]);
}

#[derive(Debug, PartialEq)]
pub enum Record {
    Output(Vec<u8>),
    /// Messages for the log.
    Errors(Vec<u8>),
    End,
}

/// Reads the records of an answer. Keeps at most one record and what was read with it.
pub struct Records<S> {
    stream: S,
    buffer: Vec<u8>,
    /// Everything before has been returned.
    start: usize,
}

impl<S: AsyncRead + Unpin> Records<S> {
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            buffer: Vec::new(),
            start: 0,
        }
    }

    pub fn poll_next(&mut self, context: &mut Context<'_>) -> Poll<io::Result<Record>> {
        loop {
            if let Some(record) = self.take()? {
                return Poll::Ready(Ok(record));
            }
            self.buffer.drain(..self.start);
            self.start = 0;

            let mut space = [0; 16 * 1024];
            let mut space = ReadBuf::new(&mut space);
            ready!(Pin::new(&mut self.stream).poll_read(context, &mut space))?;
            if space.filled().is_empty() {
                let message = "connection ended before the answer was complete";
                return Poll::Ready(Err(io::Error::new(ErrorKind::UnexpectedEof, message)));
            }
            self.buffer.extend_from_slice(space.filled());
        }
    }

    /// `None` if the next record is not complete yet.
    fn take(&mut self) -> io::Result<Option<Record>> {
        let pending = &self.buffer[self.start..];
        let Some(&[version, kind, id1, id2, length1, length2, padding, _]) =
            pending.first_chunk::<HEADER>()
        else {
            return Ok(None);
        };
        if version != VERSION || u16::from_be_bytes([id1, id2]) != REQUEST {
            return Err(invalid("not an answer in FastCGI"));
        }
        let end = HEADER + usize::from(u16::from_be_bytes([length1, length2]));
        let total = end + usize::from(padding);
        if pending.len() < total {
            return Ok(None);
        }
        let content = &pending[HEADER..end];
        let record = match kind {
            STDOUT => Record::Output(content.into()),
            STDERR => Record::Errors(content.into()),
            // The program's own status comes first.
            END_REQUEST if content.get(4) == Some(&0) => Record::End,
            END_REQUEST => return Err(invalid("backend refuses the request")),
            _ => return Err(invalid("unexpected FastCGI record")),
        };
        self.start += total;
        Ok(Some(record))
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use std::future::poll_fn;

    use super::*;

    async fn read(input: &[u8]) -> Result<Vec<Record>, ErrorKind> {
        let mut records = Records::new(input);
        let mut found = Vec::new();
        loop {
            let record = poll_fn(|context| records.poll_next(context)).await;
            match record.map_err(|error| error.kind())? {
                Record::End => return Ok(found),
                record => found.push(record),
            }
        }
    }

    #[tokio::test]
    async fn answers_are_read_and_mistakes_are_found() {
        const END: [u8; 16] = [1, 3, 0, 1, 0, 8, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0];
        let long = vec![b'x'; 65_535];
        let mut input = vec![1, 6, 0, 1, 0, 2, 3, 0, b'o', b'k', 0, 0, 0];
        input.extend([1, 7, 0, 1, 0, 1, 0, 0, b'!']);
        input.extend([1, 6, 0, 1, 0xff, 0xff, 0, 0]);
        input.extend(&long);
        let expected = [
            Record::Output(b"ok".into()),
            Record::Errors(b"!".into()),
            Record::Output(long),
        ];
        assert_eq!(read(&[&input[..], &END].concat()).await.unwrap(), expected);
        assert_eq!(read(&input).await, Err(ErrorKind::UnexpectedEof));
        assert_eq!(read(&END[..15]).await, Err(ErrorKind::UnexpectedEof));

        for (position, value) in [(0, 2), (1, 9), (3, 2), (12, 2)] {
            let mut wrong = END;
            wrong[position] = value;
            assert_eq!(read(&wrong).await, Err(ErrorKind::InvalidData));
        }
    }

    #[test]
    fn long_content_is_split() {
        let output = body_part(&vec![0; 70_000]);
        assert_eq!(output.len(), 70_000 + 2 * HEADER);
        assert_eq!(output[..8], [1, 5, 0, 1, 0xff, 0xff, 0, 0]);
        assert_eq!(body_part(b""), b"");
        assert_eq!(end_of_body(), [1, 5, 0, 1, 0, 0, 0, 0]);
    }
}
