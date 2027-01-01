//! Bounded, allocation-free IPC message queue model.

use crate::KernelError;

pub const MAX_MESSAGE_BYTES: usize = 64;
pub const QUEUE_CAPACITY: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Message {
    pub sender: u64,
    pub tag: u16,
    pub len: u8,
    pub data: [u8; MAX_MESSAGE_BYTES],
}

impl Message {
    pub fn new(sender: u64, tag: u16, payload: &[u8]) -> Result<Self, KernelError> {
        if payload.len() > MAX_MESSAGE_BYTES {
            return Err(KernelError::OutOfBounds);
        }
        let mut data = [0_u8; MAX_MESSAGE_BYTES];
        for (dst, src) in data.iter_mut().zip(payload.iter()) {
            *dst = *src;
        }
        Ok(Self {
            sender,
            tag,
            len: payload.len() as u8,
            data,
        })
    }

    pub fn payload(&self) -> &[u8] {
        let len = (self.len as usize).min(MAX_MESSAGE_BYTES);
        &self.data[..len]
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MessageQueue {
    slots: [Option<Message>; QUEUE_CAPACITY],
    head: usize,
    tail: usize,
    len: usize,
}

impl MessageQueue {
    pub const fn new() -> Self {
        Self {
            slots: [None; QUEUE_CAPACITY],
            head: 0,
            tail: 0,
            len: 0,
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn push(&mut self, message: Message) -> Result<(), KernelError> {
        if self.len == QUEUE_CAPACITY {
            return Err(KernelError::CapacityExceeded);
        }
        self.slots[self.tail] = Some(message);
        self.tail = (self.tail + 1) % QUEUE_CAPACITY;
        self.len += 1;
        Ok(())
    }

    pub fn pop(&mut self) -> Option<Message> {
        if self.len == 0 {
            return None;
        }
        let message = self.slots[self.head].take();
        self.head = (self.head + 1) % QUEUE_CAPACITY;
        self.len -= 1;
        message
    }
}

impl Default for MessageQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_roundtrip_and_bounds() {
        let message = Message::new(5, 9, b"hello").unwrap();
        assert_eq!(message.payload(), b"hello");
        assert_eq!(Message::new(1, 1, &[0; MAX_MESSAGE_BYTES]).is_ok(), true);
        assert_eq!(
            Message::new(1, 1, &[0; MAX_MESSAGE_BYTES + 1]),
            Err(KernelError::OutOfBounds)
        );
    }

    #[test]
    fn payload_clamps_manually_constructed_invalid_length() {
        let message = Message {
            sender: 1,
            tag: 2,
            len: u8::MAX,
            data: [0xab; MAX_MESSAGE_BYTES],
        };
        assert_eq!(message.payload().len(), MAX_MESSAGE_BYTES);
        assert_eq!(message.payload(), &[0xab; MAX_MESSAGE_BYTES]);

        let valid = Message::new(3, 4, b"ok").unwrap();
        assert_eq!(valid.payload(), b"ok");
    }

    #[test]
    fn queue_preserves_order_and_bounded_capacity() {
        let mut queue = MessageQueue::new();
        assert!(queue.is_empty());
        assert!(queue.pop().is_none());
        for tag in 0..QUEUE_CAPACITY as u16 {
            queue.push(Message::new(1, tag, b"x").unwrap()).unwrap();
        }
        assert_eq!(queue.len(), QUEUE_CAPACITY);
        assert_eq!(
            queue.push(Message::new(1, 99, b"x").unwrap()),
            Err(KernelError::CapacityExceeded)
        );
        for tag in 0..QUEUE_CAPACITY as u16 {
            assert_eq!(queue.pop().unwrap().tag, tag);
        }
        assert!(queue.is_empty());
    }
}
