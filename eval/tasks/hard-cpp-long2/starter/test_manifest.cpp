#include <iostream>
#include <string>
#include <vector>

#include "manifest.hpp"

using namespace hub;

static int failures = 0;

#define CHECK(cond)                                                              \
    do {                                                                         \
        if (!(cond)) {                                                           \
            std::cout << "FAIL " << __FILE__ << ":" << __LINE__ << ": " #cond "\n"; \
            ++failures;                                                          \
        }                                                                        \
    } while (0)

static std::vector<Record> samples() {
    return {
        Parcel{101, "books", 1800, 4200, 0},
        Letter{102, "invoice", 20, 2},
        Shipment{103, "Lyon", 120000, 350000, 12},
        Pallet{104, "Rotterdam", 960000, 410000, 4},
        Container{105, "Singapore", 33000000, 2500000, 18, 1},
        Return{106, "shoes", "wrong size", 900},
        Sample{107, "serum", -20, 150},
        Crate{108, "glassware", 22000, 64000, 1},
        Envelope{109, "contract", 45, 12},
        Drum{110, "solvent", 200000, 185000, 3},
        Tube{111, "posters", 900, 300},
        Bag{112, "Leeds", 4000, 30},
        ShipmentV2{201, "LYS", "Leeds", 84000, 260000, 9, 5001},
        PalletV2{202, "LYS", "Hamburg", 880000, 640000, 3, 5002},
        BagV2{203, "LYS", "Turin", 6500, 44, 5003},
    };
}

static void test_round_trip() {
    for (const Record& r : samples()) {
        auto bytes = encode_record(r);
        auto back = decode_record(bytes);
        if (!back) {
            std::cout << "FAIL round trip: could not decode " << describe_record(r) << "\n";
            ++failures;
            continue;
        }
        if (describe_record(*back) != describe_record(r)) {
            std::cout << "FAIL round trip:\n  sent " << describe_record(r) << "\n  got  " << describe_record(*back) << "\n";
            ++failures;
        }
    }
}

static void test_samples_are_valid() {
    for (const Record& r : samples()) {
        std::string err;
        if (!validate_record(r, err)) {
            std::cout << "FAIL validate rejected " << describe_record(r) << ": " << err << "\n";
            ++failures;
        }
    }
}

static void test_invalid() {
    std::string err;
    CHECK(!validate(Parcel{0, "x", 1, 1, 0}, err) && err == "id must not be 0");
    CHECK(!validate(Parcel{1, "x", 30001, 1, 0}, err) && err == "weight_g over the parcel limit");
    CHECK(!validate(Pallet{1, "x", 1, 1200001, 2}, err) && err == "weight_g over the pallet limit");
    CHECK(!validate(Container{1, "x", 1, 30000001, 2, 0}, err) && err == "weight_g over the container limit");
    CHECK(!validate(ShipmentV2{1, "LYS", "x", 1000001, 1, 1, 1}, err) && err == "weight_g over the shipment limit");
    CHECK(!validate(ShipmentV2{1, "LYS", "x", 1, 1, 1, 0}, err) && err == "seq must not be 0");
    CHECK(!validate(BagV2{1, "", "x", 1, 1, 1}, err) && err == "hub must be 1..64 characters");
    CHECK(!validate(Sample{1, "x", 61, 1}, err) && err == "temp_c must be -80..60");
    CHECK(!validate(PalletV2{1, "LYS", "x", 1, 1, 7, 1}, err) && err == "layers must be 1..6");
}

static void test_wire_format() {
    auto bytes = encode_record(Shipment{7, "Ky", 0x01020304, 5, 2});
    std::vector<std::uint8_t> expected{3, 7, 0, 0, 0, 2, 0, 'K', 'y', 4, 3, 2, 1, 5, 0, 0, 0, 2, 0};
    CHECK(bytes == expected);
    auto v2 = encode_record(ShipmentV2{7, "L", "Ky", 0x01020304, 5, 2, 9});
    std::vector<std::uint8_t> expected_v2{14, 7, 0, 0, 0, 1, 0, 'L', 2, 0, 'K', 'y', 4, 3, 2, 1, 5, 0, 0, 0, 2, 0, 9, 0, 0, 0};
    CHECK(v2 == expected_v2);
    CHECK(!decode_record({}));
    CHECK(!decode_record({99}));
    bytes.push_back(0);
    CHECK(!decode_record(bytes));
    bytes.resize(bytes.size() - 3);
    CHECK(!decode_record(bytes));
}

int main() {
    test_round_trip();
    test_samples_are_valid();
    test_invalid();
    test_wire_format();
    if (failures) {
        std::cout << failures << " check(s) failed\n";
        return 1;
    }
    std::cout << "all manifest tests passed\n";
    return 0;
}
