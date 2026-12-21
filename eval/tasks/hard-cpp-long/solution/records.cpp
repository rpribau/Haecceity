#include "records.hpp"

namespace depot {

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

// ---- Parcel ------------------------------------------------------------------------------------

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
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxParcelWeightG) {
        err = "weight_g over the parcel limit";
        return false;
    }
    if (r.volume_ml == 0) {
        err = "volume_ml must be positive";
        return false;
    }
    if (r.fragile > 1) {
        err = "fragile must be 0 or 1";
        return false;
    }
    return true;
}

// ---- Letter ------------------------------------------------------------------------------------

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
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxLetterWeightG) {
        err = "weight_g over the letter limit";
        return false;
    }
    if (r.pages == 0) {
        err = "pages must be at least 1";
        return false;
    }
    return true;
}

// ---- Shipment ----------------------------------------------------------------------------------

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
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxShipmentWeightG) {
        err = "weight_g over the shipment limit";
        return false;
    }
    if (r.volume_ml == 0) {
        err = "volume_ml must be positive";
        return false;
    }
    if (r.parcels == 0) {
        err = "a shipment needs at least one parcel";
        return false;
    }
    return true;
}

// ---- Pallet ------------------------------------------------------------------------------------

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
    if (r.volume_ml == 0) {
        err = "volume_ml must be positive";
        return false;
    }
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxPalletWeightG) {
        err = "weight_g over the pallet limit";
        return false;
    }
    if (r.layers == 0 || r.layers > 6) {
        err = "layers must be 1..6";
        return false;
    }
    return true;
}

// ---- Container ---------------------------------------------------------------------------------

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
    if (r.volume_ml == 0) {
        err = "volume_ml must be positive";
        return false;
    }
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxContainerWeightG) {
        err = "weight_g over the container limit";
        return false;
    }
    if (r.pallets == 0 || r.pallets > 24) {
        err = "pallets must be 1..24";
        return false;
    }
    if (r.reefer > 1) {
        err = "reefer must be 0 or 1";
        return false;
    }
    return true;
}

// ---- Return ------------------------------------------------------------------------------------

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
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxReturnWeightG) {
        err = "weight_g over the return limit";
        return false;
    }
    return true;
}

// ---- Sample ------------------------------------------------------------------------------------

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
    if (r.temp_c < -80 || r.temp_c > 60) {
        err = "temp_c must be -80..60";
        return false;
    }
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxSampleWeightG) {
        err = "weight_g over the sample limit";
        return false;
    }
    return true;
}

// ---- Crate -------------------------------------------------------------------------------------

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
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxCrateWeightG) {
        err = "weight_g over the crate limit";
        return false;
    }
    if (r.volume_ml == 0) {
        err = "volume_ml must be positive";
        return false;
    }
    if (r.fragile > 1) {
        err = "fragile must be 0 or 1";
        return false;
    }
    return true;
}

// ---- Envelope ----------------------------------------------------------------------------------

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
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxEnvelopeWeightG) {
        err = "weight_g over the envelope limit";
        return false;
    }
    if (r.pages == 0) {
        err = "pages must be at least 1";
        return false;
    }
    return true;
}

// ---- Drum --------------------------------------------------------------------------------------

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
    if (r.volume_ml == 0) {
        err = "volume_ml must be positive";
        return false;
    }
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxDrumWeightG) {
        err = "weight_g over the drum limit";
        return false;
    }
    if (r.hazmat > 3) {
        err = "hazmat class must be 0..3";
        return false;
    }
    return true;
}

// ---- Tube --------------------------------------------------------------------------------------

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
    if (r.length_mm == 0 || r.length_mm > 2000) {
        err = "length_mm must be 1..2000";
        return false;
    }
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxTubeWeightG) {
        err = "weight_g over the tube limit";
        return false;
    }
    return true;
}

// ---- Bag ---------------------------------------------------------------------------------------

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
    if (r.weight_g == 0) {
        err = "weight_g must be positive";
        return false;
    }
    if (r.weight_g > kMaxBagWeightG) {
        err = "weight_g over the bag limit";
        return false;
    }
    if (r.items == 0) {
        err = "items must be at least 1";
        return false;
    }
    return true;
}

// ---- tagged records ----------------------------------------------------------------------------

std::vector<std::uint8_t> encode_record(const Record& r) {
    Writer w;
    switch (r.index()) {
    case 0:
        w.u8(kParcelTag);
        encode(w, std::get<Parcel>(r));
        break;
    case 1:
        w.u8(kLetterTag);
        encode(w, std::get<Letter>(r));
        break;
    case 2:
        w.u8(kShipmentTag);
        encode(w, std::get<Shipment>(r));
        break;
    case 3:
        w.u8(kPalletTag);
        encode(w, std::get<Pallet>(r));
        break;
    case 4:
        w.u8(kContainerTag);
        encode(w, std::get<Container>(r));
        break;
    case 5:
        w.u8(kReturnTag);
        encode(w, std::get<Return>(r));
        break;
    case 6:
        w.u8(kSampleTag);
        encode(w, std::get<Sample>(r));
        break;
    case 7:
        w.u8(kCrateTag);
        encode(w, std::get<Crate>(r));
        break;
    case 8:
        w.u8(kEnvelopeTag);
        encode(w, std::get<Envelope>(r));
        break;
    case 9:
        w.u8(kDrumTag);
        encode(w, std::get<Drum>(r));
        break;
    case 10:
        w.u8(kTubeTag);
        encode(w, std::get<Tube>(r));
        break;
    case 11:
        w.u8(kBagTag);
        encode(w, std::get<Bag>(r));
        break;
    }
    return w.bytes();
}

std::optional<Record> decode_record(const std::vector<std::uint8_t>& buf) {
    Reader rd(buf);
    Record r;
    switch (rd.u8()) {
    case kParcelTag:
        r = decode_parcel(rd);
        break;
    case kLetterTag:
        r = decode_letter(rd);
        break;
    case kShipmentTag:
        r = decode_shipment(rd);
        break;
    case kPalletTag:
        r = decode_pallet(rd);
        break;
    case kContainerTag:
        r = decode_container(rd);
        break;
    case kReturnTag:
        r = decode_return(rd);
        break;
    case kSampleTag:
        r = decode_sample(rd);
        break;
    case kCrateTag:
        r = decode_crate(rd);
        break;
    case kEnvelopeTag:
        r = decode_envelope(rd);
        break;
    case kDrumTag:
        r = decode_drum(rd);
        break;
    case kTubeTag:
        r = decode_tube(rd);
        break;
    case kBagTag:
        r = decode_bag(rd);
        break;
    default:
        return std::nullopt;
    }
    if (!rd.ok() || !rd.at_end()) {
        return std::nullopt;
    }
    return r;
}

std::string describe_record(const Record& r) {
    return std::visit([](const auto& rec) { return describe(rec); }, r);
}

bool validate_record(const Record& r, std::string& err) {
    return std::visit([&](const auto& rec) { return validate(rec, err); }, r);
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
    default:
        return 0;
    }
}

}  // namespace depot
