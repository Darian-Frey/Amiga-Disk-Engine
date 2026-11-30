#include "SoundPlayer.h"

#include <QAudioDevice>
#include <QAudioSink>
#include <QMediaDevices>

#include "ade.h"

#include <algorithm>
#include <cmath>
#include <cstring>

namespace {

// A song, rendered as the audio output reads it: a few hundred
// milliseconds at a time, so nothing waits for minutes of music to be made.
class SongSource : public QIODevice {
public:
    SongSource(AdeSong *song, const QAudioFormat &format, QObject *parent)
        : QIODevice(parent), m_song(song), m_format(format) {}
    ~SongSource() override { ade_song_free(m_song); }

    bool isSequential() const override { return true; }
    bool atEnd() const override { return m_ended && QIODevice::atEnd(); }
    qint64 bytesAvailable() const override {
        return (m_ended ? 0 : 4096) + QIODevice::bytesAvailable();
    }
    quint64 framesPlayed() const { return ade_song_frames_played(m_song); }

protected:
    qint64 readData(char *data, qint64 maxlen) override {
        const qint64 frame = qint64(m_format.bytesPerFrame());
        if (m_ended || frame <= 0) return m_ended ? -1 : 0;
        const qint64 frames = std::min<qint64>(maxlen / frame, 8192);
        if (frames <= 0) return 0;
        QVector<qint16> stereo(frames * 2);
        const qint64 got = qint64(ade_song_render(m_song, stereo.data(), size_t(frames)));
        if (got < frames) m_ended = true;
        const QByteArray out = SoundPlayer::fromStereo(stereo.constData(), got, m_format);
        std::memcpy(data, out.constData(), size_t(out.size()));
        return out.isEmpty() && m_ended ? -1 : out.size();
    }
    qint64 writeData(const char *, qint64) override { return -1; }

private:
    AdeSong *m_song;
    QAudioFormat m_format;
    bool m_ended = false;
};

}  // namespace

SoundPlayer::SoundPlayer(QObject *parent) : QObject(parent) {}

SoundPlayer::~SoundPlayer() { stop(); }

QByteArray SoundPlayer::convert(const QByteArray &samples, quint32 rate,
                                const QAudioFormat &format) {
    const int outRate = format.sampleRate();
    const int channels = std::max(1, format.channelCount());
    const int width = format.bytesPerSample();
    if (samples.isEmpty() || rate == 0 || outRate <= 0 || width <= 0) return {};
    const qint64 frames =
        std::max<qint64>(1, static_cast<qint64>(std::llround(double(samples.size()) * outRate / rate)));
    QByteArray out(static_cast<qsizetype>(frames * channels * width), '\0');
    char *to = out.data();
    const double step = double(rate) / double(outRate);
    const qsizetype last = samples.size() - 1;
    for (qint64 f = 0; f < frames; ++f) {
        // Between the two samples either side, by a straight line: what a
        // filterless Amiga did not do, but a sound card at another rate
        // must do something, and this keeps the shape.
        const double at = double(f) * step;
        const qsizetype i = std::min<qsizetype>(static_cast<qsizetype>(at), last);
        const qsizetype j = std::min<qsizetype>(i + 1, last);
        const double t = at - double(i);
        const double value = (double(qint8(samples[i])) * (1.0 - t) + double(qint8(samples[j])) * t) / 128.0;
        for (int c = 0; c < channels; ++c) {
            switch (format.sampleFormat()) {
                case QAudioFormat::UInt8: {
                    const quint8 v = static_cast<quint8>(std::clamp(std::lround(value * 128.0) + 128, 0L, 255L));
                    std::memcpy(to, &v, 1);
                    break;
                }
                case QAudioFormat::Int16: {
                    const qint16 v = static_cast<qint16>(std::clamp(std::lround(value * 32768.0), -32768L, 32767L));
                    std::memcpy(to, &v, 2);
                    break;
                }
                case QAudioFormat::Int32: {
                    const qint32 v = static_cast<qint32>(
                        std::clamp<double>(std::round(value * 2147483648.0), -2147483648.0, 2147483647.0));
                    std::memcpy(to, &v, 4);
                    break;
                }
                case QAudioFormat::Float: {
                    const float v = static_cast<float>(value);
                    std::memcpy(to, &v, 4);
                    break;
                }
                default:
                    return {};
            }
            to += width;
        }
    }
    return out;
}

QByteArray SoundPlayer::fromStereo(const qint16 *stereo, qsizetype frames,
                                   const QAudioFormat &format) {
    const int channels = std::max(1, format.channelCount());
    const int width = format.bytesPerSample();
    if (frames <= 0 || width <= 0) return {};
    QByteArray out(frames * channels * width, '\0');
    char *to = out.data();
    for (qsizetype f = 0; f < frames; ++f) {
        const double left = stereo[2 * f] / 32768.0;
        const double right = stereo[2 * f + 1] / 32768.0;
        for (int c = 0; c < channels; ++c) {
            const double value = channels == 1 ? (left + right) / 2 : c == 0 ? left : c == 1 ? right : 0.0;
            switch (format.sampleFormat()) {
                case QAudioFormat::UInt8: {
                    const quint8 v = static_cast<quint8>(std::clamp(std::lround(value * 128.0) + 128, 0L, 255L));
                    std::memcpy(to, &v, 1);
                    break;
                }
                case QAudioFormat::Int16: {
                    const qint16 v = static_cast<qint16>(std::clamp(std::lround(value * 32768.0), -32768L, 32767L));
                    std::memcpy(to, &v, 2);
                    break;
                }
                case QAudioFormat::Int32: {
                    const qint32 v = static_cast<qint32>(
                        std::clamp<double>(std::round(value * 2147483648.0), -2147483648.0, 2147483647.0));
                    std::memcpy(to, &v, 4);
                    break;
                }
                case QAudioFormat::Float: {
                    const float v = static_cast<float>(value);
                    std::memcpy(to, &v, 4);
                    break;
                }
                default:
                    return {};
            }
            to += width;
        }
    }
    return out;
}

bool SoundPlayer::playSong(const QByteArray &module, double from) {
    stop();
    const QAudioDevice device = QMediaDevices::defaultAudioOutput();
    if (device.isNull() || module.isEmpty()) return false;
    // 16-bit stereo at 48,000 if the device takes it; else its own format,
    // rendered at its own rate, so nothing is resampled.
    QAudioFormat format;
    format.setSampleRate(48000);
    format.setChannelCount(2);
    format.setSampleFormat(QAudioFormat::Int16);
    if (!device.isFormatSupported(format)) format = device.preferredFormat();
    if (format.sampleRate() <= 0) return false;
    AdeSong *song = ade_song_open(reinterpret_cast<const uint8_t *>(module.constData()),
                                  size_t(module.size()), quint32(format.sampleRate()));
    if (!song) return false;
    // Part-way: the song played unheard up to there, since its state is
    // built tick by tick from its start.
    m_songFrom = 0.0;
    if (from > 0.0) {
        const auto frames = quint64(std::llround(from * format.sampleRate()));
        m_songFrom = double(ade_song_skip(song, frames)) / format.sampleRate();
    }
    auto *source = new SongSource(song, format, this);
    source->open(QIODevice::ReadOnly);
    return start(format, source);
}

double SoundPlayer::songSeconds() const {
    if (!m_source || !m_sink) return 0.0;
    // What has been heard, not what has been rendered ahead of it, from
    // where it started.
    return m_songFrom + double(m_sink->processedUSecs()) / 1e6;
}

bool SoundPlayer::play(const QByteArray &samples, quint32 rate) {
    stop();
    const QAudioDevice device = QMediaDevices::defaultAudioOutput();
    if (device.isNull() || samples.isEmpty() || rate == 0) return false;
    // The sound as it is if the device takes it; else the device's own
    // format, which it always takes.
    QAudioFormat format;
    format.setSampleRate(static_cast<int>(rate));
    format.setChannelCount(1);
    format.setSampleFormat(QAudioFormat::Int16);
    if (!device.isFormatSupported(format)) format = device.preferredFormat();
    const QByteArray pcm = convert(samples, rate, format);
    if (pcm.isEmpty()) return false;
    m_buffer.close();
    m_buffer.setData(pcm);
    m_buffer.open(QIODevice::ReadOnly);
    return start(format, &m_buffer);
}

bool SoundPlayer::start(const QAudioFormat &format, QIODevice *source) {
    if (source != &m_buffer) m_source = source;
    m_sink = new QAudioSink(QMediaDevices::defaultAudioOutput(), format, this);
    connect(m_sink, &QAudioSink::stateChanged, this, [this](QAudio::State state) {
        // Idle: everything was played. Stopped with an error: the device went.
        if (state == QAudio::IdleState ||
            (state == QAudio::StoppedState && m_sink && m_sink->error() != QAudio::NoError)) {
            stop();
        }
    });
    m_sink->start(source);
    if (m_sink->error() != QAudio::NoError) {
        stop();
        return false;
    }
    return true;
}

void SoundPlayer::stop() {
    if (!m_sink) return;
    QAudioSink *sink = m_sink;
    m_sink = nullptr;
    sink->disconnect(this);
    sink->stop();
    // Later, not now: stop() may be running inside the sink's own signal.
    sink->deleteLater();
    m_buffer.close();
    // After the sink, which reads it until it stops.
    if (m_source) {
        m_source->deleteLater();
        m_source = nullptr;
    }
    emit finished();
}
