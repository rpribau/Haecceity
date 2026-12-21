#include "matrix.hpp"

Matrix::Matrix(std::size_t rows, std::size_t cols)
    : rows_(rows), cols_(cols), data_(rows * cols, 0.0) {}

double& Matrix::at(std::size_t r, std::size_t c) { return data_[r * cols_ + c]; }

double Matrix::at(std::size_t r, std::size_t c) const { return data_[r * cols_ + c]; }

bool Matrix::operator==(const Matrix& other) const {
    return rows_ == other.rows_ && cols_ == other.cols_ && data_ == other.data_;
}
