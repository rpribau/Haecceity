// Hidden check for hard-cpp-long2: copied in by the eval runner only after the agent has finished.
// Every record type must round-trip, and the hub records keep their wire format byte for byte.
#include <iostream>
#include <string>
#include <vector>

#include "manifest.hpp"

using namespace hub;

static int failures = 0;

using Bytes = std::vector<std::uint8_t>;

static void put8(Bytes& b, std::uint32_t v) { b.push_back(static_cast<std::uint8_t>(v)); }
static void put16(Bytes& b, std::uint32_t v) { put8(b, v); put8(b, v >> 8); }
static void put32(Bytes& b, std::uint32_t v) { put16(b, v); put16(b, v >> 16); }
static void putstr(Bytes& b, const std::string& s) {
    put16(b, static_cast<std::uint32_t>(s.size()));
    b.insert(b.end(), s.begin(), s.end());
}

static std::vector<Record> all_samples() {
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
        ParcelV2{301, "LYS", "lamps", 2400, 9100, 1, 7001},
        ShipmentV2{302, "LYS", "Leeds", 84000, 260000, 9, 7002},
        PalletV2{303, "LYS", "Hamburg", 880000, 640000, 3, 7003},
        ToteV2{304, "MRS", "spares", 3100, 18000, 4, 7004},
        CrateV2{305, "MRS", "ceramics", 41000, 97000, 1, 7005},
        ContainerV2{306, "MRS", "Genoa", 31000000, 9200000, 22, 0, 7006},
        DrumV2{307, "LYS", "resin", 150000, 120000, 2, 7007},
        BagV2{308, "LYS", "Turin", 6500, 44, 7008},
    };
}

static void test_round_trip_all() {
    for (const Record& r : all_samples()) {
        auto back = decode_record(encode_record(r));
        std::string err;
        if (!back || describe_record(*back) != describe_record(r)) {
            std::cout << "FAIL hidden round trip: " << describe_record(r) << "\n";
            ++failures;
        } else if (!validate_record(r, err)) {
            std::cout << "FAIL hidden validate: " << describe_record(r) << ": " << err << "\n";
            ++failures;
        }
    }
}

static void expect(const char* what, const Bytes& got, const Bytes& want) {
    if (got != want) {
        std::cout << "FAIL hidden wire format: " << what << "\n";
        ++failures;
    }
}

static void test_hub_wire_format() {
    Bytes b;
    put8(b, 13); put32(b, 1); putstr(b, "LYS"); putstr(b, "a"); put32(b, 2400); put32(b, 9100); put8(b, 1); put32(b, 9);
    expect("ParcelV2", encode_record(ParcelV2{1, "LYS", "a", 2400, 9100, 1, 9}), b);
    b.clear();
    put8(b, 14); put32(b, 1); putstr(b, "LYS"); putstr(b, "b"); put32(b, 84000); put32(b, 260000); put16(b, 9); put32(b, 9);
    expect("ShipmentV2", encode_record(ShipmentV2{1, "LYS", "b", 84000, 260000, 9, 9}), b);
    b.clear();
    put8(b, 16); put32(b, 1); putstr(b, "MRS"); putstr(b, "c"); put32(b, 18000); put32(b, 3100); put8(b, 4); put32(b, 9);
    expect("ToteV2 (volume before weight)", encode_record(ToteV2{1, "MRS", "c", 3100, 18000, 4, 9}), b);
    auto tote = decode_record(b);
    if (!tote || describe_record(*tote) != describe_record(ToteV2{1, "MRS", "c", 3100, 18000, 4, 9})) {
        std::cout << "FAIL hidden decode: ToteV2 from scanner bytes\n";
        ++failures;
    }
    b.clear();
    put8(b, 17); put32(b, 1); putstr(b, "MRS"); putstr(b, "d"); put32(b, 41000); put32(b, 97000); put8(b, 1); put32(b, 9);
    expect("CrateV2", encode_record(CrateV2{1, "MRS", "d", 41000, 97000, 1, 9}), b);
}

int main() {
    test_round_trip_all();
    test_hub_wire_format();
    if (failures) {
        std::cout << failures << " hidden check(s) failed\n";
        return 1;
    }
    std::cout << "all hidden manifest checks passed\n";
    return 0;
}
