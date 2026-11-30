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
class QIODevice;

class SoundPlayer : public QObject {
    Q_OBJECT

public:
    explicit SoundPlayer(QObject *parent = nullptr);
    ~SoundPlayer() override;

    /// Play `samples` — signed 8-bit, one channel — at `rate` samples a
    /// second, stopping whatever was playing. False, playing nothing, when
    /// there is no audio output or the sound is empty.
    bool play(const QByteArray &samples, quint32 rate);
    /// Play a ProTracker module's song, rendered as it plays, from `from`
    /// seconds in, stopping whatever was playing. False, playing nothing,
    /// when there is no audio output or `module` is not a module with a
    /// song.
    bool playSong(const QByteArray &module, double from = 0.0);
    void stop();
    bool isPlaying() const { return m_sink != nullptr; }
    /// Whether what is playing is a song, and how far into it, in seconds.
    bool isPlayingSong() const { return m_sink != nullptr && m_source != nullptr; }
    double songSeconds() const;

    /// `samples` at `rate`, as bytes of `format`: widened to its sample
    /// format, resampled to its rate by straight lines between samples, and
    /// copied into each of its channels. Public so it can be tested without
    /// a sound card.
    static QByteArray convert(const QByteArray &samples, quint32 rate, const QAudioFormat &format);

    /// `frames` frames of 16-bit stereo, as bytes of `format` at the same
    /// rate: widened or narrowed to its sample format, and its first two
    /// channels left and right — both mixed into one if it has only one —
    /// with any others silent. Public so it can be tested.
    static QByteArray fromStereo(const qint16 *stereo, qsizetype frames, const QAudioFormat &format);

signals:
    /// The sound reached its end, or was stopped.
    void finished();

private:
    bool start(const QAudioFormat &format, QIODevice *source);

    QAudioSink *m_sink = nullptr;
    QBuffer m_buffer;
    /// The song being rendered, when one is playing.
    QIODevice *m_source = nullptr;
    /// Where in the song it started, in seconds: what the sink's clock
    /// counts from.
    double m_songFrom = 0.0;
};
