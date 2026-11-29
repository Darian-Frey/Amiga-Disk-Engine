// Playing a sound a disk holds (F-033): an IFF 8SVX sound's signed 8-bit
// samples, at their own rate, through the system's default audio output.
//
// The Amiga's audio hardware played 8-bit samples at whatever rate a channel
// was set to; a sound card plays the formats and rates it offers. So the
// samples are converted — widened, and resampled when the device will not
// take their rate — to a format the device accepts, and nothing about the
// sound is assumed beyond what the file says.

#pragma once

#include <QAudioFormat>
#include <QBuffer>
#include <QByteArray>
#include <QObject>

class QAudioSink;

class SoundPlayer : public QObject {
    Q_OBJECT

public:
    explicit SoundPlayer(QObject *parent = nullptr);
    ~SoundPlayer() override;

    /// Play `samples` — signed 8-bit, one channel — at `rate` samples a
    /// second, stopping whatever was playing. False, playing nothing, when
    /// there is no audio output or the sound is empty.
    bool play(const QByteArray &samples, quint32 rate);
    void stop();
    bool isPlaying() const { return m_sink != nullptr; }

    /// `samples` at `rate`, as bytes of `format`: widened to its sample
    /// format, resampled to its rate by straight lines between samples, and
    /// copied into each of its channels. Public so it can be tested without
    /// a sound card.
    static QByteArray convert(const QByteArray &samples, quint32 rate, const QAudioFormat &format);

signals:
    /// The sound reached its end, or was stopped.
    void finished();

private:
    QAudioSink *m_sink = nullptr;
    QBuffer m_buffer;
};
