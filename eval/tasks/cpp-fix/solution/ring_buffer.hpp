#pragma once
#include <cstddef>

// Fixed-capacity FIFO queue.
template <typename T, std::size_t N>
class RingBuffer {
public:
    bool push(const T& value) {
        if (full()) return false;
        data_[(head_ + size_) % N] = value;
        ++size_;
        return true;
    }

    bool pop(T& out) {
        if (size_ == 0) return false;
        out = data_[head_];
        head_ = (head_ + 1) % N;
        --size_;
        return true;
    }

    bool full() const { return size_ == N; }
    std::size_t size() const { return size_; }

private:
    T data_[N] = {};
    std::size_t head_ = 0;
    std::size_t size_ = 0;
};
