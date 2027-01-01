// A radio that isn't there, for SoapySDR: one tone at 7.2 MHz, as loud as the gain lets it be.
// It writes every change it is asked for into the file "calls" beside it, and does what it
// finds in the file "orders": overflow, gone, silent, hang. Only for crates/server/tests/soapy.rs.

#include <SoapySDR/Device.hpp>
#include <SoapySDR/Errors.hpp>
#include <SoapySDR/Logger.hpp>
#include <SoapySDR/Registry.hpp>

#include <chrono>
#include <cmath>
#include <cstdio>
#include <dlfcn.h>
#include <fstream>
#include <map>
#include <stdexcept>
#include <string>
#include <thread>

using Clock = std::chrono::steady_clock;

static const double TONE = 7.2e6;

static std::string beside(const char *name) {
    Dl_info here;
    dladdr(reinterpret_cast<void *>(&beside), &here);
    std::string path = here.dli_fname;
    return path.substr(0, path.rfind('/') + 1) + name;
}

static void called(const std::string &what) { std::ofstream(beside("calls"), std::ios::app) << what << std::endl; }

static std::string plain(double value) {
    char text[40];
    std::snprintf(text, sizeof text, "%.10g", value);
    return text;
}

class Tone : public SoapySDR::Device {
    double center = 1e6, rate = 1e6, rf = 0, intermediate = 20;
    bool automatic = true, active = false;
    std::string antenna = "RX";
    Clock::time_point since;
    unsigned long long given = 0;
    double phase = 0;

  public:
    Tone() { called("open"); }
    ~Tone() override { called("close"); }

    std::string getDriverKey() const override { return "cqtone"; }
    std::string getHardwareKey() const override { return "Tone"; }
    size_t getNumChannels(const int direction) const override { return direction == SOAPY_SDR_RX ? 1 : 0; }

    std::vector<std::string> listAntennas(const int, const size_t) const override { return {"RX", "Loop"}; }
    void setAntenna(const int, const size_t, const std::string &name) override {
        called("antenna " + name);
        antenna = name;
    }
    std::string getAntenna(const int, const size_t) const override { return antenna; }

    std::vector<std::string> listGains(const int, const size_t) const override { return {"IFGR", "RFGR"}; }
    bool hasGainMode(const int, const size_t) const override { return true; }
    void setGainMode(const int, const size_t, const bool on) override {
        if (on != automatic) called(on ? "gain auto" : "gain by hand");
        automatic = on;
    }
    SoapySDR::Range getGainRange(const int, const size_t, const std::string &name) const override {
        return name == "RFGR" ? SoapySDR::Range(0, 9) : SoapySDR::Range(20, 59);
    }
    void setGain(const int, const size_t, const std::string &name, const double value) override {
        called("gain " + name + " " + plain(value));
        (name == "RFGR" ? rf : intermediate) = value;
    }

    SoapySDR::RangeList getFrequencyRange(const int, const size_t) const override { return {SoapySDR::Range(1e3, 2e9)}; }
    void setFrequency(const int, const size_t, const double hz, const SoapySDR::Kwargs &) override {
        called("center " + plain(hz));
        // As some drivers do: a warning, and it stays.
        if (hz > 1.9e9) return SoapySDR::log(SOAPY_SDR_WARNING, "out of\nrange");
        center = hz;
    }
    double getFrequency(const int, const size_t) const override { return center; }

    void setSampleRate(const int, const size_t, const double value) override {
        called("rate " + plain(value));
        if (value == 333000) throw std::runtime_error("no such rate");
        if (active) called("changed the rate while it was sending");
        rate = value;
    }
    double getSampleRate(const int, const size_t) const override { return rate; }

    SoapySDR::ArgInfoList getSettingInfo() const override {
        SoapySDR::ArgInfo notch;
        notch.key = "rfnotch_ctrl";
        return {notch};
    }
    void writeSetting(const std::string &key, const std::string &value) override { called("setting " + key + "=" + value); }

    SoapySDR::Stream *setupStream(const int, const std::string &format, const std::vector<size_t> &, const SoapySDR::Kwargs &) override {
        if (format != "CF32") throw std::runtime_error("only CF32");
        return reinterpret_cast<SoapySDR::Stream *>(this);
    }
    void closeStream(SoapySDR::Stream *) override { called("stream closed"); }
    size_t getStreamMTU(SoapySDR::Stream *) const override { return 65536; }
    int activateStream(SoapySDR::Stream *, const int, const long long, const size_t) override {
        active = true;
        since = Clock::now();
        given = 0;
        return 0;
    }
    int deactivateStream(SoapySDR::Stream *, const int, const long long) override {
        active = false;
        return 0;
    }

    int readStream(SoapySDR::Stream *, void *const *buffers, const size_t most, int &, long long &, const long patience) override {
        std::string order;
        std::ifstream(beside("orders")) >> order;
        if (order == "overflow") {
            std::remove(beside("orders").c_str());
            return SOAPY_SDR_OVERFLOW;
        }
        if (order == "gone") return SOAPY_SDR_NOT_SUPPORTED;
        if (order == "silent") return SOAPY_SDR_TIMEOUT;
        const auto until = Clock::now() + std::chrono::microseconds(patience);
        for (;;) {
            const double seconds = std::chrono::duration<double>(Clock::now() - since).count();
            const auto due = static_cast<unsigned long long>(seconds * rate);
            // It holds a quarter of a second, and loses what comes beyond.
            if (due > given + rate / 4) {
                given = due;
                return SOAPY_SDR_OVERFLOW;
            }
            if (due > given) {
                const size_t count = std::min<size_t>(most, due - given);
                const double less = automatic ? 6 : rf * 3 + intermediate - 20;
                const double loud = 0.5 * std::pow(10, -less / 20), step = 2 * M_PI * (TONE - center) / rate;
                const bool heard = std::fabs(TONE - center) < rate / 2;
                auto *out = static_cast<float *>(buffers[0]);
                for (size_t i = 0; i < count; i++) {
                    out[2 * i] = heard ? static_cast<float>(loud * std::cos(phase)) : 0;
                    out[2 * i + 1] = heard ? static_cast<float>(loud * std::sin(phase)) : 0;
                    phase = std::fmod(phase + step, 2 * M_PI);
                }
                given += count;
                return static_cast<int>(count);
            }
            if (Clock::now() >= until) return SOAPY_SDR_TIMEOUT;
            std::this_thread::sleep_for(std::chrono::microseconds(500));
        }
    }
};

static SoapySDR::KwargsList find(const SoapySDR::Kwargs &wanted) {
    SoapySDR::Kwargs one{{"label", "Made-up tone\x1b[1m"}, {"serial", "T1"}};
    const auto serial = wanted.find("serial");
    if (serial != wanted.end() && serial->second != "T1") return {};
    return {one};
}

static SoapySDR::Device *make(const SoapySDR::Kwargs &) { return new Tone(); }

static SoapySDR::Registry registered("cqtone", &find, &make, SOAPY_SDR_ABI_VERSION);
