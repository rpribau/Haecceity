#pragma once

// Wire format and validation for every record type the depot exchanges.
// Each record is a one-byte tag followed by its fields in declaration order; integers are
// little-endian and strings are a u16 length followed by the bytes.

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <variant>
#include <vector>

namespace depot {

class Writer {
public:
    void u8(std::uint8_t v);
    void u16(std::uint16_t v);
    void u32(std::uint32_t v);
    void i32(std::int32_t v);
    void str(const std::string& v);
    const std::vector<std::uint8_t>& bytes() const { return buf_; }

private:
    std::vector<std::uint8_t> buf_;
};

class Reader {
public:
    explicit Reader(const std::vector<std::uint8_t>& buf) : buf_(buf) {}
    std::uint8_t u8();
    std::uint16_t u16();
    std::uint32_t u32();
    std::int32_t i32();
    std::string str();
    bool ok() const { return ok_; }
    bool at_end() const { return pos_ == buf_.size(); }

private:
    bool need(std::size_t n);
    const std::vector<std::uint8_t>& buf_;
    std::size_t pos_ = 0;
    bool ok_ = true;
};

struct Parcel {
    std::uint32_t id{};
    std::string label;
    std::uint32_t weight_g{};
    std::uint32_t volume_ml{};
    std::uint8_t fragile{};
};

struct Letter {
    std::uint32_t id{};
    std::string label;
    std::uint32_t weight_g{};
    std::uint16_t pages{};
};

struct Shipment {
    std::uint32_t id{};
    std::string dest;
    std::uint32_t weight_g{};
    std::uint32_t volume_ml{};
    std::uint16_t parcels{};
};

struct Pallet {
    std::uint32_t id{};
    std::string dest;
    std::uint32_t volume_ml{};
    std::uint32_t weight_g{};
    std::uint8_t layers{};
};

struct Container {
    std::uint32_t id{};
    std::string dest;
    std::uint32_t volume_ml{};
    std::uint32_t weight_g{};
    std::uint16_t pallets{};
    std::uint8_t reefer{};
};

struct Return {
    std::uint32_t id{};
    std::string label;
    std::string reason;
    std::uint32_t weight_g{};
};

struct Sample {
    std::uint32_t id{};
    std::string label;
    std::int32_t temp_c{};
    std::uint32_t weight_g{};
};

struct Crate {
    std::uint32_t id{};
    std::string label;
    std::uint32_t weight_g{};
    std::uint32_t volume_ml{};
    std::uint8_t fragile{};
};

struct Envelope {
    std::uint32_t id{};
    std::string label;
    std::uint32_t weight_g{};
    std::uint16_t pages{};
};

struct Drum {
    std::uint32_t id{};
    std::string label;
    std::uint32_t volume_ml{};
    std::uint32_t weight_g{};
    std::uint8_t hazmat{};
};

struct Tube {
    std::uint32_t id{};
    std::string label;
    std::uint32_t length_mm{};
    std::uint32_t weight_g{};
};

struct Bag {
    std::uint32_t id{};
    std::string dest;
    std::uint32_t weight_g{};
    std::uint16_t items{};
};

using Record = std::variant<Parcel, Letter, Shipment, Pallet, Container, Return, Sample, Crate, Envelope, Drum, Tube, Bag>;

void encode(Writer& w, const Parcel& r);
Parcel decode_parcel(Reader& rd);
std::string describe(const Parcel& r);
bool validate(const Parcel& r, std::string& err);

void encode(Writer& w, const Letter& r);
Letter decode_letter(Reader& rd);
std::string describe(const Letter& r);
bool validate(const Letter& r, std::string& err);

void encode(Writer& w, const Shipment& r);
Shipment decode_shipment(Reader& rd);
std::string describe(const Shipment& r);
bool validate(const Shipment& r, std::string& err);

void encode(Writer& w, const Pallet& r);
Pallet decode_pallet(Reader& rd);
std::string describe(const Pallet& r);
bool validate(const Pallet& r, std::string& err);

void encode(Writer& w, const Container& r);
Container decode_container(Reader& rd);
std::string describe(const Container& r);
bool validate(const Container& r, std::string& err);

void encode(Writer& w, const Return& r);
Return decode_return(Reader& rd);
std::string describe(const Return& r);
bool validate(const Return& r, std::string& err);

void encode(Writer& w, const Sample& r);
Sample decode_sample(Reader& rd);
std::string describe(const Sample& r);
bool validate(const Sample& r, std::string& err);

void encode(Writer& w, const Crate& r);
Crate decode_crate(Reader& rd);
std::string describe(const Crate& r);
bool validate(const Crate& r, std::string& err);

void encode(Writer& w, const Envelope& r);
Envelope decode_envelope(Reader& rd);
std::string describe(const Envelope& r);
bool validate(const Envelope& r, std::string& err);

void encode(Writer& w, const Drum& r);
Drum decode_drum(Reader& rd);
std::string describe(const Drum& r);
bool validate(const Drum& r, std::string& err);

void encode(Writer& w, const Tube& r);
Tube decode_tube(Reader& rd);
std::string describe(const Tube& r);
bool validate(const Tube& r, std::string& err);

void encode(Writer& w, const Bag& r);
Bag decode_bag(Reader& rd);
std::string describe(const Bag& r);
bool validate(const Bag& r, std::string& err);

// Encodes any record with its tag.
std::vector<std::uint8_t> encode_record(const Record& r);
// Decodes one tagged record; std::nullopt on an unknown tag, short input or trailing bytes.
std::optional<Record> decode_record(const std::vector<std::uint8_t>& buf);
std::string describe_record(const Record& r);
bool validate_record(const Record& r, std::string& err);

// The weight limit in grams for a record tag, 0 for an unknown tag.
std::uint32_t max_weight_g(std::uint8_t tag);

}  // namespace depot
