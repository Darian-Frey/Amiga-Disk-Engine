#include "SoundPlayer.h"

#include <QAudioDevice>
#include <QAudioSink>
#include <QMediaDevices>

#include <algorithm>
#include <cmath>
#include <cstring>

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
    m_sink = new QAudioSink(device, format, this);
    connect(m_sink, &QAudioSink::stateChanged, this, [this](QAudio::State state) {
        // Idle: everything was played. Stopped with an error: the device went.
        if (state == QAudio::IdleState ||
            (state == QAudio::StoppedState && m_sink && m_sink->error() != QAudio::NoError)) {
            stop();
        }
    });
    m_sink->start(&m_buffer);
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
    emit finished();
}
