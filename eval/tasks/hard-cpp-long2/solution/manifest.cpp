#include "manifest.hpp"

namespace hub {

namespace {

constexpr std::size_t kMaxText = 64;

constexpr std::uint8_t kParcelTag = 1;
constexpr std::uint8_t kLetterTag = 2;
constexpr std::uint8_t kShipmentTag = 3;
constexpr std::uint8_t kPalletTag = 4;
constexpr std::uint8_t kContainerTag = 5;
constexpr std::uint8_t kReturnTag = 6;
constexpr std::uint8_t kSampleTag = 7;
constexpr std::uint8_t kCrateTag = 8;
constexpr std::uint8_t kEnvelopeTag = 9;
constexpr std::uint8_t kDrumTag = 10;
constexpr std::uint8_t kTubeTag = 11;
constexpr std::uint8_t kBagTag = 12;
constexpr std::uint8_t kParcelV2Tag = 13;
constexpr std::uint8_t kShipmentV2Tag = 14;
constexpr std::uint8_t kPalletV2Tag = 15;
constexpr std::uint8_t kToteV2Tag = 16;
constexpr std::uint8_t kCrateV2Tag = 17;
constexpr std::uint8_t kContainerV2Tag = 18;
constexpr std::uint8_t kDrumV2Tag = 19;
constexpr std::uint8_t kBagV2Tag = 20;

constexpr std::uint32_t kMaxParcelWeightG = 30000;
constexpr std::uint32_t kMaxLetterWeightG = 2000;
constexpr std::uint32_t kMaxShipmentWeightG = 1000000;
constexpr std::uint32_t kMaxPalletWeightG = 1200000;
constexpr std::uint32_t kMaxContainerWeightG = 30000000;
constexpr std::uint32_t kMaxReturnWeightG = 30000;
constexpr std::uint32_t kMaxSampleWeightG = 5000;
constexpr std::uint32_t kMaxCrateWeightG = 80000;
constexpr std::uint32_t kMaxEnvelopeWeightG = 1000;
constexpr std::uint32_t kMaxDrumWeightG = 250000;
constexpr std::uint32_t kMaxTubeWeightG = 10000;
constexpr std::uint32_t kMaxBagWeightG = 20000;
constexpr std::uint32_t kMaxToteWeightG = 25000;

bool check_text(const std::string& s, const char* field, std::string& err) {
    if (s.empty() || s.size() > kMaxText) {
        err = std::string(field) + " must be 1..64 characters";
        return false;
    }
    return true;
}

}  // namespace

void Writer::u8(std::uint8_t v) {
    buf_.push_back(v);
}

void Writer::u16(std::uint16_t v) {
    buf_.push_back(static_cast<std::uint8_t>(v));
    buf_.push_back(static_cast<std::uint8_t>(v >> 8));
}

void Writer::u32(std::uint32_t v) {
    for (int i = 0; i < 4; ++i) {
        buf_.push_back(static_cast<std::uint8_t>(v >> (8 * i)));
    }
}

void Writer::i32(std::int32_t v) {
    u32(static_cast<std::uint32_t>(v));
}

void Writer::str(const std::string& v) {
    u16(static_cast<std::uint16_t>(v.size()));
    buf_.insert(buf_.end(), v.begin(), v.end());
}

bool Reader::need(std::size_t n) {
    if (!ok_ || buf_.size() - pos_ < n) {
        ok_ = false;
        return false;
    }
    return true;
}

std::uint8_t Reader::u8() {
    return need(1) ? buf_[pos_++] : 0;
}

std::uint16_t Reader::u16() {
    if (!need(2)) {
        return 0;
    }
    std::uint16_t v = static_cast<std::uint16_t>(buf_[pos_] | (buf_[pos_ + 1] << 8));
    pos_ += 2;
    return v;
}

std::uint32_t Reader::u32() {
    if (!need(4)) {
        return 0;
    }
    std::uint32_t v = 0;
    for (int i = 0; i < 4; ++i) {
        v |= static_cast<std::uint32_t>(buf_[pos_ + i]) << (8 * i);
    }
    pos_ += 4;
    return v;
}

std::int32_t Reader::i32() {
    return static_cast<std::int32_t>(u32());
}

std::string Reader::str() {
    std::uint16_t n = u16();
    if (!need(n)) {
        return "";
    }
    std::string s(buf_.begin() + static_cast<std::ptrdiff_t>(pos_), buf_.begin() + static_cast<std::ptrdiff_t>(pos_ + n));
    pos_ += n;
    return s;
}

// ---- Parcel ---------------------------------------------------------------------------------

void encode(Writer& w, const Parcel& r) {
    w.u32(r.id);
    w.str(r.label);
    w.u32(r.weight_g);
    w.u32(r.volume_ml);
    w.u8(r.fragile);
}

Parcel decode_parcel(Reader& rd) {
    Parcel r;
    r.id = rd.u32();
    r.label = rd.str();
    r.weight_g = rd.u32();
    r.volume_ml = rd.u32();
    r.fragile = rd.u8();
    return r;
}

std::string describe(const Parcel& r) {
    std::string s = "Parcel #" + std::to_string(r.id);
    s += " label=" + r.label;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " fragile=" + std::to_string(r.fragile);
    return s;
}

bool validate(const Parcel& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxParcelWeightG) {
        err = "weight_g over the parcel limit";
        return false;
    }
    return true;
}

// ---- Letter ---------------------------------------------------------------------------------

void encode(Writer& w, const Letter& r) {
    w.u32(r.id);
    w.str(r.label);
    w.u32(r.weight_g);
    w.u16(r.pages);
}

Letter decode_letter(Reader& rd) {
    Letter r;
    r.id = rd.u32();
    r.label = rd.str();
    r.weight_g = rd.u32();
    r.pages = rd.u16();
    return r;
}

std::string describe(const Letter& r) {
    std::string s = "Letter #" + std::to_string(r.id);
    s += " label=" + r.label;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " pages=" + std::to_string(r.pages);
    return s;
}

bool validate(const Letter& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxLetterWeightG) {
        err = "weight_g over the letter limit";
        return false;
    }
    if (r.pages == 0) {
        err = "pages must not be 0";
        return false;
    }
    return true;
}

// ---- Shipment -------------------------------------------------------------------------------

void encode(Writer& w, const Shipment& r) {
    w.u32(r.id);
    w.str(r.dest);
    w.u32(r.weight_g);
    w.u32(r.volume_ml);
    w.u16(r.parcels);
}

Shipment decode_shipment(Reader& rd) {
    Shipment r;
    r.id = rd.u32();
    r.dest = rd.str();
    r.weight_g = rd.u32();
    r.volume_ml = rd.u32();
    r.parcels = rd.u16();
    return r;
}

std::string describe(const Shipment& r) {
    std::string s = "Shipment #" + std::to_string(r.id);
    s += " dest=" + r.dest;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " parcels=" + std::to_string(r.parcels);
    return s;
}

bool validate(const Shipment& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.dest, "dest", err)) {
        return false;
    }
    if (r.weight_g > kMaxShipmentWeightG) {
        err = "weight_g over the shipment limit";
        return false;
    }
    return true;
}

// ---- Pallet ---------------------------------------------------------------------------------

void encode(Writer& w, const Pallet& r) {
    w.u32(r.id);
    w.str(r.dest);
    w.u32(r.volume_ml);
    w.u32(r.weight_g);
    w.u8(r.layers);
}

Pallet decode_pallet(Reader& rd) {
    Pallet r;
    r.id = rd.u32();
    r.dest = rd.str();
    r.volume_ml = rd.u32();
    r.weight_g = rd.u32();
    r.layers = rd.u8();
    return r;
}

std::string describe(const Pallet& r) {
    std::string s = "Pallet #" + std::to_string(r.id);
    s += " dest=" + r.dest;
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " layers=" + std::to_string(r.layers);
    return s;
}

bool validate(const Pallet& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.dest, "dest", err)) {
        return false;
    }
    if (r.weight_g > kMaxPalletWeightG) {
        err = "weight_g over the pallet limit";
        return false;
    }
    if (r.layers < 1 || r.layers > 6) {
        err = "layers must be 1..6";
        return false;
    }
    return true;
}

// ---- Container ------------------------------------------------------------------------------

void encode(Writer& w, const Container& r) {
    w.u32(r.id);
    w.str(r.dest);
    w.u32(r.volume_ml);
    w.u32(r.weight_g);
    w.u16(r.pallets);
    w.u8(r.reefer);
}

Container decode_container(Reader& rd) {
    Container r;
    r.id = rd.u32();
    r.dest = rd.str();
    r.volume_ml = rd.u32();
    r.weight_g = rd.u32();
    r.pallets = rd.u16();
    r.reefer = rd.u8();
    return r;
}

std::string describe(const Container& r) {
    std::string s = "Container #" + std::to_string(r.id);
    s += " dest=" + r.dest;
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " pallets=" + std::to_string(r.pallets);
    s += " reefer=" + std::to_string(r.reefer);
    return s;
}

bool validate(const Container& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.dest, "dest", err)) {
        return false;
    }
    if (r.weight_g > kMaxContainerWeightG) {
        err = "weight_g over the container limit";
        return false;
    }
    if (r.pallets > 40) {
        err = "pallets must be 0..40";
        return false;
    }
    return true;
}

// ---- Return ---------------------------------------------------------------------------------

void encode(Writer& w, const Return& r) {
    w.u32(r.id);
    w.str(r.label);
    w.str(r.reason);
    w.u32(r.weight_g);
}

Return decode_return(Reader& rd) {
    Return r;
    r.id = rd.u32();
    r.label = rd.str();
    r.reason = rd.str();
    r.weight_g = rd.u32();
    return r;
}

std::string describe(const Return& r) {
    std::string s = "Return #" + std::to_string(r.id);
    s += " label=" + r.label;
    s += " reason=" + r.reason;
    s += " weight_g=" + std::to_string(r.weight_g);
    return s;
}

bool validate(const Return& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (!check_text(r.reason, "reason", err)) {
        return false;
    }
    if (r.weight_g > kMaxReturnWeightG) {
        err = "weight_g over the return limit";
        return false;
    }
    return true;
}

// ---- Sample ---------------------------------------------------------------------------------

void encode(Writer& w, const Sample& r) {
    w.u32(r.id);
    w.str(r.label);
    w.i32(r.temp_c);
    w.u32(r.weight_g);
}

Sample decode_sample(Reader& rd) {
    Sample r;
    r.id = rd.u32();
    r.label = rd.str();
    r.temp_c = rd.i32();
    r.weight_g = rd.u32();
    return r;
}

std::string describe(const Sample& r) {
    std::string s = "Sample #" + std::to_string(r.id);
    s += " label=" + r.label;
    s += " temp_c=" + std::to_string(r.temp_c);
    s += " weight_g=" + std::to_string(r.weight_g);
    return s;
}

bool validate(const Sample& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxSampleWeightG) {
        err = "weight_g over the sample limit";
        return false;
    }
    if (r.temp_c < -80 || r.temp_c > 60) {
        err = "temp_c must be -80..60";
        return false;
    }
    return true;
}

// ---- Crate ----------------------------------------------------------------------------------

void encode(Writer& w, const Crate& r) {
    w.u32(r.id);
    w.str(r.label);
    w.u32(r.weight_g);
    w.u32(r.volume_ml);
    w.u8(r.fragile);
}

Crate decode_crate(Reader& rd) {
    Crate r;
    r.id = rd.u32();
    r.label = rd.str();
    r.weight_g = rd.u32();
    r.volume_ml = rd.u32();
    r.fragile = rd.u8();
    return r;
}

std::string describe(const Crate& r) {
    std::string s = "Crate #" + std::to_string(r.id);
    s += " label=" + r.label;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " fragile=" + std::to_string(r.fragile);
    return s;
}

bool validate(const Crate& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxCrateWeightG) {
        err = "weight_g over the crate limit";
        return false;
    }
    return true;
}

// ---- Envelope -------------------------------------------------------------------------------

void encode(Writer& w, const Envelope& r) {
    w.u32(r.id);
    w.str(r.label);
    w.u32(r.weight_g);
    w.u16(r.pages);
}

Envelope decode_envelope(Reader& rd) {
    Envelope r;
    r.id = rd.u32();
    r.label = rd.str();
    r.weight_g = rd.u32();
    r.pages = rd.u16();
    return r;
}

std::string describe(const Envelope& r) {
    std::string s = "Envelope #" + std::to_string(r.id);
    s += " label=" + r.label;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " pages=" + std::to_string(r.pages);
    return s;
}

bool validate(const Envelope& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxEnvelopeWeightG) {
        err = "weight_g over the envelope limit";
        return false;
    }
    if (r.pages == 0) {
        err = "pages must not be 0";
        return false;
    }
    return true;
}

// ---- Drum -----------------------------------------------------------------------------------

void encode(Writer& w, const Drum& r) {
    w.u32(r.id);
    w.str(r.label);
    w.u32(r.volume_ml);
    w.u32(r.weight_g);
    w.u8(r.hazmat);
}

Drum decode_drum(Reader& rd) {
    Drum r;
    r.id = rd.u32();
    r.label = rd.str();
    r.volume_ml = rd.u32();
    r.weight_g = rd.u32();
    r.hazmat = rd.u8();
    return r;
}

std::string describe(const Drum& r) {
    std::string s = "Drum #" + std::to_string(r.id);
    s += " label=" + r.label;
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " hazmat=" + std::to_string(r.hazmat);
    return s;
}

bool validate(const Drum& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxDrumWeightG) {
        err = "weight_g over the drum limit";
        return false;
    }
    if (r.hazmat > 9) {
        err = "hazmat must be 0..9";
        return false;
    }
    return true;
}

// ---- Tube -----------------------------------------------------------------------------------

void encode(Writer& w, const Tube& r) {
    w.u32(r.id);
    w.str(r.label);
    w.u32(r.length_mm);
    w.u32(r.weight_g);
}

Tube decode_tube(Reader& rd) {
    Tube r;
    r.id = rd.u32();
    r.label = rd.str();
    r.length_mm = rd.u32();
    r.weight_g = rd.u32();
    return r;
}

std::string describe(const Tube& r) {
    std::string s = "Tube #" + std::to_string(r.id);
    s += " label=" + r.label;
    s += " length_mm=" + std::to_string(r.length_mm);
    s += " weight_g=" + std::to_string(r.weight_g);
    return s;
}

bool validate(const Tube& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxTubeWeightG) {
        err = "weight_g over the tube limit";
        return false;
    }
    if (r.length_mm == 0 || r.length_mm > 3000) {
        err = "length_mm must be 1..3000";
        return false;
    }
    return true;
}

// ---- Bag ------------------------------------------------------------------------------------

void encode(Writer& w, const Bag& r) {
    w.u32(r.id);
    w.str(r.dest);
    w.u32(r.weight_g);
    w.u16(r.items);
}

Bag decode_bag(Reader& rd) {
    Bag r;
    r.id = rd.u32();
    r.dest = rd.str();
    r.weight_g = rd.u32();
    r.items = rd.u16();
    return r;
}

std::string describe(const Bag& r) {
    std::string s = "Bag #" + std::to_string(r.id);
    s += " dest=" + r.dest;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " items=" + std::to_string(r.items);
    return s;
}

bool validate(const Bag& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.dest, "dest", err)) {
        return false;
    }
    if (r.weight_g > kMaxBagWeightG) {
        err = "weight_g over the bag limit";
        return false;
    }
    if (r.items == 0) {
        err = "items must not be 0";
        return false;
    }
    return true;
}

// ---- ParcelV2 -------------------------------------------------------------------------------

void encode(Writer& w, const ParcelV2& r) {
    w.u32(r.id);
    w.str(r.hub);
    w.str(r.label);
    w.u32(r.weight_g);
    w.u32(r.volume_ml);
    w.u8(r.fragile);
    w.u32(r.seq);
}

ParcelV2 decode_parcel_v2(Reader& rd) {
    ParcelV2 r;
    r.id = rd.u32();
    r.hub = rd.str();
    r.label = rd.str();
    r.weight_g = rd.u32();
    r.volume_ml = rd.u32();
    r.fragile = rd.u8();
    r.seq = rd.u32();
    return r;
}

std::string describe(const ParcelV2& r) {
    std::string s = "ParcelV2 #" + std::to_string(r.id);
    s += " hub=" + r.hub;
    s += " label=" + r.label;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " fragile=" + std::to_string(r.fragile);
    s += " seq=" + std::to_string(r.seq);
    return s;
}

bool validate(const ParcelV2& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.hub, "hub", err)) {
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxParcelWeightG) {
        err = "weight_g over the parcel limit";
        return false;
    }
    if (r.seq == 0) {
        err = "seq must not be 0";
        return false;
    }
    return true;
}

// ---- ShipmentV2 -----------------------------------------------------------------------------

void encode(Writer& w, const ShipmentV2& r) {
    w.u32(r.id);
    w.str(r.hub);
    w.str(r.dest);
    w.u32(r.weight_g);
    w.u32(r.volume_ml);
    w.u16(r.parcels);
    w.u32(r.seq);
}

ShipmentV2 decode_shipment_v2(Reader& rd) {
    ShipmentV2 r;
    r.id = rd.u32();
    r.hub = rd.str();
    r.dest = rd.str();
    r.weight_g = rd.u32();
    r.volume_ml = rd.u32();
    r.parcels = rd.u16();
    r.seq = rd.u32();
    return r;
}

std::string describe(const ShipmentV2& r) {
    std::string s = "ShipmentV2 #" + std::to_string(r.id);
    s += " hub=" + r.hub;
    s += " dest=" + r.dest;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " parcels=" + std::to_string(r.parcels);
    s += " seq=" + std::to_string(r.seq);
    return s;
}

bool validate(const ShipmentV2& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.hub, "hub", err)) {
        return false;
    }
    if (!check_text(r.dest, "dest", err)) {
        return false;
    }
    if (r.weight_g > kMaxShipmentWeightG) {
        err = "weight_g over the shipment limit";
        return false;
    }
    if (r.seq == 0) {
        err = "seq must not be 0";
        return false;
    }
    return true;
}

// ---- PalletV2 -------------------------------------------------------------------------------

void encode(Writer& w, const PalletV2& r) {
    w.u32(r.id);
    w.str(r.hub);
    w.str(r.dest);
    w.u32(r.volume_ml);
    w.u32(r.weight_g);
    w.u8(r.layers);
    w.u32(r.seq);
}

PalletV2 decode_pallet_v2(Reader& rd) {
    PalletV2 r;
    r.id = rd.u32();
    r.hub = rd.str();
    r.dest = rd.str();
    r.volume_ml = rd.u32();
    r.weight_g = rd.u32();
    r.layers = rd.u8();
    r.seq = rd.u32();
    return r;
}

std::string describe(const PalletV2& r) {
    std::string s = "PalletV2 #" + std::to_string(r.id);
    s += " hub=" + r.hub;
    s += " dest=" + r.dest;
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " layers=" + std::to_string(r.layers);
    s += " seq=" + std::to_string(r.seq);
    return s;
}

bool validate(const PalletV2& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.hub, "hub", err)) {
        return false;
    }
    if (!check_text(r.dest, "dest", err)) {
        return false;
    }
    if (r.weight_g > kMaxPalletWeightG) {
        err = "weight_g over the pallet limit";
        return false;
    }
    if (r.layers < 1 || r.layers > 6) {
        err = "layers must be 1..6";
        return false;
    }
    if (r.seq == 0) {
        err = "seq must not be 0";
        return false;
    }
    return true;
}

// ---- ToteV2 ---------------------------------------------------------------------------------

void encode(Writer& w, const ToteV2& r) {
    w.u32(r.id);
    w.str(r.hub);
    w.str(r.label);
    w.u32(r.volume_ml);
    w.u32(r.weight_g);
    w.u8(r.slots);
    w.u32(r.seq);
}

ToteV2 decode_tote_v2(Reader& rd) {
    ToteV2 r;
    r.id = rd.u32();
    r.hub = rd.str();
    r.label = rd.str();
    r.volume_ml = rd.u32();
    r.weight_g = rd.u32();
    r.slots = rd.u8();
    r.seq = rd.u32();
    return r;
}

std::string describe(const ToteV2& r) {
    std::string s = "ToteV2 #" + std::to_string(r.id);
    s += " hub=" + r.hub;
    s += " label=" + r.label;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " slots=" + std::to_string(r.slots);
    s += " seq=" + std::to_string(r.seq);
    return s;
}

bool validate(const ToteV2& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.hub, "hub", err)) {
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxToteWeightG) {
        err = "weight_g over the tote limit";
        return false;
    }
    if (r.slots < 1 || r.slots > 8) {
        err = "slots must be 1..8";
        return false;
    }
    if (r.seq == 0) {
        err = "seq must not be 0";
        return false;
    }
    return true;
}

// ---- CrateV2 --------------------------------------------------------------------------------

void encode(Writer& w, const CrateV2& r) {
    w.u32(r.id);
    w.str(r.hub);
    w.str(r.label);
    w.u32(r.weight_g);
    w.u32(r.volume_ml);
    w.u8(r.fragile);
    w.u32(r.seq);
}

CrateV2 decode_crate_v2(Reader& rd) {
    CrateV2 r;
    r.id = rd.u32();
    r.hub = rd.str();
    r.label = rd.str();
    r.weight_g = rd.u32();
    r.volume_ml = rd.u32();
    r.fragile = rd.u8();
    r.seq = rd.u32();
    return r;
}

std::string describe(const CrateV2& r) {
    std::string s = "CrateV2 #" + std::to_string(r.id);
    s += " hub=" + r.hub;
    s += " label=" + r.label;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " fragile=" + std::to_string(r.fragile);
    s += " seq=" + std::to_string(r.seq);
    return s;
}

bool validate(const CrateV2& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.hub, "hub", err)) {
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxCrateWeightG) {
        err = "weight_g over the crate limit";
        return false;
    }
    if (r.seq == 0) {
        err = "seq must not be 0";
        return false;
    }
    return true;
}

// ---- ContainerV2 ----------------------------------------------------------------------------

void encode(Writer& w, const ContainerV2& r) {
    w.u32(r.id);
    w.str(r.hub);
    w.str(r.dest);
    w.u32(r.volume_ml);
    w.u32(r.weight_g);
    w.u16(r.pallets);
    w.u8(r.reefer);
    w.u32(r.seq);
}

ContainerV2 decode_container_v2(Reader& rd) {
    ContainerV2 r;
    r.id = rd.u32();
    r.hub = rd.str();
    r.dest = rd.str();
    r.volume_ml = rd.u32();
    r.weight_g = rd.u32();
    r.pallets = rd.u16();
    r.reefer = rd.u8();
    r.seq = rd.u32();
    return r;
}

std::string describe(const ContainerV2& r) {
    std::string s = "ContainerV2 #" + std::to_string(r.id);
    s += " hub=" + r.hub;
    s += " dest=" + r.dest;
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " pallets=" + std::to_string(r.pallets);
    s += " reefer=" + std::to_string(r.reefer);
    s += " seq=" + std::to_string(r.seq);
    return s;
}

bool validate(const ContainerV2& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.hub, "hub", err)) {
        return false;
    }
    if (!check_text(r.dest, "dest", err)) {
        return false;
    }
    if (r.weight_g > kMaxContainerWeightG) {
        err = "weight_g over the container limit";
        return false;
    }
    if (r.pallets > 40) {
        err = "pallets must be 0..40";
        return false;
    }
    if (r.seq == 0) {
        err = "seq must not be 0";
        return false;
    }
    return true;
}

// ---- DrumV2 ---------------------------------------------------------------------------------

void encode(Writer& w, const DrumV2& r) {
    w.u32(r.id);
    w.str(r.hub);
    w.str(r.label);
    w.u32(r.volume_ml);
    w.u32(r.weight_g);
    w.u8(r.hazmat);
    w.u32(r.seq);
}

DrumV2 decode_drum_v2(Reader& rd) {
    DrumV2 r;
    r.id = rd.u32();
    r.hub = rd.str();
    r.label = rd.str();
    r.volume_ml = rd.u32();
    r.weight_g = rd.u32();
    r.hazmat = rd.u8();
    r.seq = rd.u32();
    return r;
}

std::string describe(const DrumV2& r) {
    std::string s = "DrumV2 #" + std::to_string(r.id);
    s += " hub=" + r.hub;
    s += " label=" + r.label;
    s += " volume_ml=" + std::to_string(r.volume_ml);
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " hazmat=" + std::to_string(r.hazmat);
    s += " seq=" + std::to_string(r.seq);
    return s;
}

bool validate(const DrumV2& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.hub, "hub", err)) {
        return false;
    }
    if (!check_text(r.label, "label", err)) {
        return false;
    }
    if (r.weight_g > kMaxDrumWeightG) {
        err = "weight_g over the drum limit";
        return false;
    }
    if (r.hazmat > 9) {
        err = "hazmat must be 0..9";
        return false;
    }
    if (r.seq == 0) {
        err = "seq must not be 0";
        return false;
    }
    return true;
}

// ---- BagV2 ----------------------------------------------------------------------------------

void encode(Writer& w, const BagV2& r) {
    w.u32(r.id);
    w.str(r.hub);
    w.str(r.dest);
    w.u32(r.weight_g);
    w.u16(r.items);
    w.u32(r.seq);
}

BagV2 decode_bag_v2(Reader& rd) {
    BagV2 r;
    r.id = rd.u32();
    r.hub = rd.str();
    r.dest = rd.str();
    r.weight_g = rd.u32();
    r.items = rd.u16();
    r.seq = rd.u32();
    return r;
}

std::string describe(const BagV2& r) {
    std::string s = "BagV2 #" + std::to_string(r.id);
    s += " hub=" + r.hub;
    s += " dest=" + r.dest;
    s += " weight_g=" + std::to_string(r.weight_g);
    s += " items=" + std::to_string(r.items);
    s += " seq=" + std::to_string(r.seq);
    return s;
}

bool validate(const BagV2& r, std::string& err) {
    if (r.id == 0) {
        err = "id must not be 0";
        return false;
    }
    if (!check_text(r.hub, "hub", err)) {
        return false;
    }
    if (!check_text(r.dest, "dest", err)) {
        return false;
    }
    if (r.weight_g > kMaxBagWeightG) {
        err = "weight_g over the bag limit";
        return false;
    }
    if (r.items == 0) {
        err = "items must not be 0";
        return false;
    }
    if (r.seq == 0) {
        err = "seq must not be 0";
        return false;
    }
    return true;
}

// ---- dispatch ---------------------------------------------------------------------------------

namespace {

struct TaggedEncoder {
    Writer& w;
    void operator()(const Parcel& r) const {
        w.u8(kParcelTag);
        encode(w, r);
    }
    void operator()(const Letter& r) const {
        w.u8(kLetterTag);
        encode(w, r);
    }
    void operator()(const Shipment& r) const {
        w.u8(kShipmentTag);
        encode(w, r);
    }
    void operator()(const Pallet& r) const {
        w.u8(kPalletTag);
        encode(w, r);
    }
    void operator()(const Container& r) const {
        w.u8(kContainerTag);
        encode(w, r);
    }
    void operator()(const Return& r) const {
        w.u8(kReturnTag);
        encode(w, r);
    }
    void operator()(const Sample& r) const {
        w.u8(kSampleTag);
        encode(w, r);
    }
    void operator()(const Crate& r) const {
        w.u8(kCrateTag);
        encode(w, r);
    }
    void operator()(const Envelope& r) const {
        w.u8(kEnvelopeTag);
        encode(w, r);
    }
    void operator()(const Drum& r) const {
        w.u8(kDrumTag);
        encode(w, r);
    }
    void operator()(const Tube& r) const {
        w.u8(kTubeTag);
        encode(w, r);
    }
    void operator()(const Bag& r) const {
        w.u8(kBagTag);
        encode(w, r);
    }
    void operator()(const ParcelV2& r) const {
        w.u8(kParcelV2Tag);
        encode(w, r);
    }
    void operator()(const ShipmentV2& r) const {
        w.u8(kShipmentV2Tag);
        encode(w, r);
    }
    void operator()(const PalletV2& r) const {
        w.u8(kPalletV2Tag);
        encode(w, r);
    }
    void operator()(const ToteV2& r) const {
        w.u8(kToteV2Tag);
        encode(w, r);
    }
    void operator()(const CrateV2& r) const {
        w.u8(kCrateV2Tag);
        encode(w, r);
    }
    void operator()(const ContainerV2& r) const {
        w.u8(kContainerV2Tag);
        encode(w, r);
    }
    void operator()(const DrumV2& r) const {
        w.u8(kDrumV2Tag);
        encode(w, r);
    }
    void operator()(const BagV2& r) const {
        w.u8(kBagV2Tag);
        encode(w, r);
    }
};

}  // namespace

std::vector<std::uint8_t> encode_record(const Record& r) {
    Writer w;
    std::visit(TaggedEncoder{w}, r);
    return w.bytes();
}

std::optional<Record> decode_record(const std::vector<std::uint8_t>& buf) {
    Reader rd(buf);
    std::uint8_t tag = rd.u8();
    if (!rd.ok()) {
        return std::nullopt;
    }
    std::optional<Record> out;
    switch (tag) {
    case kParcelTag:
        out = decode_parcel(rd);
        break;
    case kLetterTag:
        out = decode_letter(rd);
        break;
    case kShipmentTag:
        out = decode_shipment(rd);
        break;
    case kPalletTag:
        out = decode_pallet(rd);
        break;
    case kContainerTag:
        out = decode_container(rd);
        break;
    case kReturnTag:
        out = decode_return(rd);
        break;
    case kSampleTag:
        out = decode_sample(rd);
        break;
    case kCrateTag:
        out = decode_crate(rd);
        break;
    case kEnvelopeTag:
        out = decode_envelope(rd);
        break;
    case kDrumTag:
        out = decode_drum(rd);
        break;
    case kTubeTag:
        out = decode_tube(rd);
        break;
    case kBagTag:
        out = decode_bag(rd);
        break;
    case kParcelV2Tag:
        out = decode_parcel_v2(rd);
        break;
    case kShipmentV2Tag:
        out = decode_shipment_v2(rd);
        break;
    case kPalletV2Tag:
        out = decode_pallet_v2(rd);
        break;
    case kToteV2Tag:
        out = decode_tote_v2(rd);
        break;
    case kCrateV2Tag:
        out = decode_crate_v2(rd);
        break;
    case kContainerV2Tag:
        out = decode_container_v2(rd);
        break;
    case kDrumV2Tag:
        out = decode_drum_v2(rd);
        break;
    case kBagV2Tag:
        out = decode_bag_v2(rd);
        break;
    default:
        return std::nullopt;
    }
    if (!rd.ok() || !rd.at_end()) {
        return std::nullopt;
    }
    return out;
}

std::string describe_record(const Record& r) {
    return std::visit([](const auto& rec) { return describe(rec); }, r);
}

bool validate_record(const Record& r, std::string& err) {
    return std::visit([&err](const auto& rec) { return validate(rec, err); }, r);
}

std::uint32_t max_weight_g(std::uint8_t tag) {
    switch (tag) {
    case kParcelTag:
        return kMaxParcelWeightG;
    case kLetterTag:
        return kMaxLetterWeightG;
    case kShipmentTag:
        return kMaxShipmentWeightG;
    case kPalletTag:
        return kMaxPalletWeightG;
    case kContainerTag:
        return kMaxContainerWeightG;
    case kReturnTag:
        return kMaxReturnWeightG;
    case kSampleTag:
        return kMaxSampleWeightG;
    case kCrateTag:
        return kMaxCrateWeightG;
    case kEnvelopeTag:
        return kMaxEnvelopeWeightG;
    case kDrumTag:
        return kMaxDrumWeightG;
    case kTubeTag:
        return kMaxTubeWeightG;
    case kBagTag:
        return kMaxBagWeightG;
    case kParcelV2Tag:
        return kMaxParcelWeightG;
    case kShipmentV2Tag:
        return kMaxShipmentWeightG;
    case kPalletV2Tag:
        return kMaxPalletWeightG;
    case kToteV2Tag:
        return kMaxToteWeightG;
    case kCrateV2Tag:
        return kMaxCrateWeightG;
    case kContainerV2Tag:
        return kMaxContainerWeightG;
    case kDrumV2Tag:
        return kMaxDrumWeightG;
    case kBagV2Tag:
        return kMaxBagWeightG;
    default:
        return 0;
    }
}

}  // namespace hub
