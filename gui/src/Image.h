// RAII wrappers over the C ABI (D-001).
//
// The ABI hands out raw pointers with explicit free functions, which is right
// for a C interface and wrong to use directly from C++. Everything below owns
// exactly one handle and releases it once, so no path through the UI can leak
// or double-free — including the ones that throw.

#pragma once

#include <ade.h>

#include "HexView.h"
#include "SegmentBar.h"

#include <QByteArray>
#include <QImage>
#include <QString>
#include <QVector>

#include <memory>
#include <vector>
#include <optional>
#include <utility>

namespace ade {

// Amiga names are Latin-1, and the ABI hands them over as bytes precisely so
// the caller decides. This is that decision, in one place: every name in the
// UI goes through here.
inline QString latin1(AdeBytes bytes) {
    if (!bytes.data || bytes.len == 0) return {};
    return QString::fromLatin1(reinterpret_cast<const char *>(bytes.data),
                               static_cast<int>(bytes.len));
}

inline QByteArray bytes(AdeBytes b) {
    if (!b.data || b.len == 0) return {};
    return QByteArray(reinterpret_cast<const char *>(b.data), static_cast<int>(b.len));
}

// A directory listing. Move-only: two owners would free it twice.
/// A host name as an Amiga one: Latin-1 bytes, which is what AmigaDOS stores.
///
/// False when a character has no Latin-1 byte. `QString::toLatin1` would
/// quietly put a `?` there instead, and a file renamed on its way onto a disk
/// is one nobody finds again.
inline bool amigaName(const QString &name, QByteArray *out) {
    out->clear();
    for (const QChar c : name) {
        if (c.unicode() > 0xFF) return false;
        out->append(static_cast<char>(c.unicode()));
    }
    return true;
}

/// How an edit or a save turned out (D-018), with ADE's reason when it did not.
struct EditResult {
    AdeResult code = ADE_INTERNAL;
    QString message;
    quint32 block = 0;
    bool ok() const { return code == ADE_OK; }
};

/// One line of a disassembly (F-032).
struct AsmLine {
    AdeAsmKind kind = ADE_ASM_NOTE;
    bool hasOffset = false;
    quint64 offset = 0;
    quint32 length = 0;
    QString text;
    /// What the line does, in words; empty when there is nothing to explain.
    QString comment;
    /// Where control goes from it, for colouring.
    AdeAsmFlow flow = ADE_FLOW_NONE;
    /// The offsets it refers to, for following it and for finding what
    /// refers to a line.
    QVector<quint64> targets;
};

/// A disassembly, or why there is none.
struct Disassembly {
    /// Empty when there is a listing.
    QString refusal;
    QVector<AsmLine> lines;
    /// False when the file could not be read at all.
    bool read = false;
    /// The engine's listing, kept for its names.
    std::shared_ptr<AdeDisasm> handle;

    /// The offset of the place `name` names — a label, `h1_0042`, a symbol,
    /// the user's name — or nothing.
    std::optional<quint64> locate(const QString &name) const {
        if (!handle) return std::nullopt;
        const QByteArray utf8 = name.trimmed().toUtf8();
        uint64_t at = 0;
        const AdeBytes text{reinterpret_cast<const uint8_t *>(utf8.constData()),
                            static_cast<size_t>(utf8.size())};
        if (ade_disasm_locate(handle.get(), text, &at) != ADE_OK) return std::nullopt;
        return at;
    }
};

/// Take an engine listing into Qt types, freeing it.
inline Disassembly takeDisassembly(AdeDisasm *raw) {
    Disassembly out;
    if (!raw) return out;
    out.read = true;
    out.refusal = QString::fromUtf8(bytes(ade_disasm_refusal(raw)));
    const size_t count = ade_disasm_count(raw);
    out.lines.reserve(static_cast<int>(count));
    for (size_t i = 0; i < count; ++i) {
        AdeAsmLine line{};
        if (ade_disasm_line(raw, i, &line) != ADE_OK) continue;
        AsmLine taken{line.kind, line.has_offset, line.offset, line.length,
                      QString::fromUtf8(bytes(line.text)),
                      QString::fromUtf8(bytes(line.comment)), ade_disasm_line_flow(raw, i), {}};
        const size_t targets = ade_disasm_line_targets(raw, i, nullptr, 0);
        if (targets > 0) {
            std::vector<uint64_t> offsets(targets);
            ade_disasm_line_targets(raw, i, offsets.data(), targets);
            taken.targets.reserve(static_cast<int>(targets));
            for (uint64_t o : offsets) taken.targets.append(o);
        }
        out.lines.append(std::move(taken));
    }
    out.handle = std::shared_ptr<AdeDisasm>(raw, ade_disasm_free);
    return out;
}

/// A program's runs for the segment bar (F-036); empty when it is not code.
inline QVector<SegmentBar::Run> takeSegments(AdeSegments *raw) {
    QVector<SegmentBar::Run> out;
    if (!raw) return out;
    const size_t count = ade_segments_count(raw);
    out.reserve(static_cast<int>(count));
    for (size_t i = 0; i < count; ++i) {
        AdeSegment s{};
        if (ade_segments_get(raw, i, &s) != ADE_OK) continue;
        out.append(SegmentBar::Run{s.hunk, s.start, s.length, s.class_, s.has_offset, s.offset});
    }
    ade_segments_free(raw);
    return out;
}

/// A graph laid out by the engine to draw (F-036), or why there is none.
struct Graph {
    QString refusal;
    QVector<AdeGraphNode> nodes;
    QVector<QString> labels;
    QVector<AdeGraphEdge> edges;
};

/// Take an engine graph into Qt types, freeing it.
inline Graph takeGraph(AdeGraph *raw) {
    Graph out;
    if (!raw) {
        out.refusal = QStringLiteral("the file could not be read");
        return out;
    }
    out.refusal = QString::fromUtf8(bytes(ade_graph_refusal(raw)));
    for (size_t i = 0; i < ade_graph_node_count(raw); ++i) {
        AdeGraphNode n{};
        if (ade_graph_node(raw, i, &n) != ADE_OK) continue;
        out.nodes.append(n);
        out.labels.append(QString::fromUtf8(bytes(n.label)));
    }
    for (size_t i = 0; i < ade_graph_edge_count(raw); ++i) {
        AdeGraphEdge e{};
        if (ade_graph_edge(raw, i, &e) == ADE_OK) out.edges.append(e);
    }
    ade_graph_free(raw);
    return out;
}

/// What the health report finds wrong with a disk's blocks, and its counts,
/// for the map (F-027).
struct DiskDamage {
    QVector<QPair<quint32, int>> blocks;
    AdeBlockCounts counts{};
};

/// One decoded setting (F-033).
struct DecodedField {
    QString group;
    QString label;
    QString value;
    /// `0xRRGGBB` for a colour setting, or -1.
    int colour = -1;
};

/// A file in words, or why it is not (F-033).
struct Decoded {
    /// Empty when the file was decoded.
    QString refusal;
    QString title;
    QVector<DecodedField> fields;
    /// Null when the file holds no picture.
    QImage picture;
    QString caption;
    /// A picture pixel's shape, width to height: 1 x 2 for an icon.
    QSize pixelShape{1, 1};
    /// False when the file could not be read at all.
    bool read = false;
    /// What can be played of it: signed 8-bit samples and their rate.
    struct Sound {
        QString name;
        quint32 rate = 0;
        QByteArray samples;
    };
    QVector<Sound> sounds;
    /// A ProTracker module's bytes, to play its song, and how long it plays;
    /// empty for any other file.
    QByteArray song;
    double songSeconds = 0;
};

/// Take an engine decoding into Qt types, freeing it.
inline Decoded takeDecoded(AdeDecoded *raw) {
    Decoded out;
    if (!raw) return out;
    out.read = true;
    out.refusal = QString::fromUtf8(bytes(ade_decoded_refusal(raw)));
    out.title = QString::fromUtf8(bytes(ade_decoded_title(raw)));
    const size_t count = ade_decoded_count(raw);
    for (size_t i = 0; i < count; ++i) {
        AdeDecodedField field{};
        if (ade_decoded_field(raw, i, &field) != ADE_OK) continue;
        out.fields.append(DecodedField{QString::fromUtf8(bytes(field.group)),
                                       QString::fromUtf8(bytes(field.label)),
                                       QString::fromUtf8(bytes(field.value)), field.colour});
    }
    uint32_t width = 0;
    uint32_t height = 0;
    const uint32_t *pixels = ade_decoded_picture(raw, &width, &height);
    if (pixels && width > 0 && height > 0) {
        // Copied: the pixels belong to the handle, which is freed below.
        out.picture = QImage(reinterpret_cast<const uchar *>(pixels), static_cast<int>(width),
                             static_cast<int>(height), static_cast<int>(width * 4),
                             QImage::Format_ARGB32)
                          .copy();
        out.caption = QString::fromUtf8(bytes(ade_decoded_picture_caption(raw)));
        uint32_t pw = 1;
        uint32_t ph = 1;
        if (ade_decoded_picture_pixel_shape(raw, &pw, &ph) == ADE_OK && pw > 0 && ph > 0) {
            out.pixelShape = QSize(static_cast<int>(pw), static_cast<int>(ph));
        }
    }
    for (size_t i = 0; i < ade_decoded_sound_count(raw); ++i) {
        uint32_t rate = 0;
        size_t count = 0;
        const int8_t *samples = ade_decoded_sound(raw, i, &rate, &count);
        if (!samples || count == 0) continue;
        out.sounds.append({QString::fromUtf8(bytes(ade_decoded_sound_name(raw, i))), rate,
                           QByteArray(reinterpret_cast<const char *>(samples),
                                      static_cast<qsizetype>(count))});
    }
    double seconds = -1;
    out.song = bytes(ade_decoded_song(raw, &seconds));
    out.songSeconds = std::max(0.0, seconds);
    ade_decoded_free(raw);
    return out;
}

class Listing {
public:
    Listing() = default;
    explicit Listing(AdeListing *raw) : m_raw(raw) {}
    ~Listing() { ade_listing_free(m_raw); }

    Listing(const Listing &) = delete;
    Listing &operator=(const Listing &) = delete;
    Listing(Listing &&other) noexcept : m_raw(std::exchange(other.m_raw, nullptr)) {}
    Listing &operator=(Listing &&other) noexcept {
        if (this != &other) {
            ade_listing_free(m_raw);
            m_raw = std::exchange(other.m_raw, nullptr);
        }
        return *this;
    }

    explicit operator bool() const { return m_raw != nullptr; }
    size_t count() const { return ade_listing_count(m_raw); }
    /// Entry `index`'s comment, or empty (F-039).
    QString comment(size_t index) const { return latin1(ade_listing_comment(m_raw, index)); }

    bool entry(size_t index, AdeEntry *out) const {
        return ade_listing_entry(m_raw, index, out) == ADE_OK;
    }

private:
    AdeListing *m_raw = nullptr;
};

// A device's partition table. Move-only, like every other handle.
/// A content search over one image (F-021).
///
/// Unlike every other handle here, one of these exists even when the search
/// could not run: `error()` is then non-empty and `count()` is zero. That is
/// the whole point — "the pattern was refused" and "the pattern is not on this
/// disk" are different answers, and a null handle would collapse them.
class Search {
public:
    Search() = default;
    explicit Search(AdeSearch *raw) : m_raw(raw) {}
    ~Search() { ade_find_free(m_raw); }

    Search(const Search &) = delete;
    Search &operator=(const Search &) = delete;
    Search(Search &&other) noexcept : m_raw(std::exchange(other.m_raw, nullptr)) {}
    Search &operator=(Search &&other) noexcept {
        if (this != &other) {
            ade_find_free(m_raw);
            m_raw = std::exchange(other.m_raw, nullptr);
        }
        return *this;
    }

    explicit operator bool() const { return m_raw != nullptr; }
    size_t count() const { return ade_find_count(m_raw); }
    bool wasHex() const { return ade_find_was_hex(m_raw); }
    /// Why the pattern was refused; empty when it was not.
    QString error() const { return latin1(ade_find_error(m_raw)); }

    bool at(size_t index, AdeMatch *out) const {
        return ade_find_match(m_raw, index, out) == ADE_OK;
    }

private:
    AdeSearch *m_raw = nullptr;
};

class Partitions {
public:
    Partitions() = default;
    explicit Partitions(AdePartitions *raw) : m_raw(raw) {}
    ~Partitions() { ade_partitions_free(m_raw); }

    Partitions(const Partitions &) = delete;
    Partitions &operator=(const Partitions &) = delete;
    Partitions(Partitions &&other) noexcept : m_raw(std::exchange(other.m_raw, nullptr)) {}
    Partitions &operator=(Partitions &&other) noexcept {
        if (this != &other) {
            ade_partitions_free(m_raw);
            m_raw = std::exchange(other.m_raw, nullptr);
        }
        return *this;
    }

    explicit operator bool() const { return m_raw != nullptr; }
    size_t count() const { return ade_partitions_count(m_raw); }

    bool at(size_t index, AdePartition *out) const {
        return ade_partitions_entry(m_raw, index, out) == ADE_OK;
    }
    /// Where partition `index` sits, how it boots, its filesystem named.
    bool place(size_t index, AdePartitionPlace *out) const {
        return ade_partitions_place(m_raw, index, out) == ADE_OK;
    }
    /// Where partitions may go on the disk.
    bool shape(AdeTableShape *out) const { return ade_partitions_shape(m_raw, out) == ADE_OK; }

private:
    AdePartitions *m_raw = nullptr;
};

// A file's contents.
class Buffer {
public:
    Buffer() = default;
    explicit Buffer(AdeBuffer *raw) : m_raw(raw) {}
    ~Buffer() { ade_buffer_free(m_raw); }

    Buffer(const Buffer &) = delete;
    Buffer &operator=(const Buffer &) = delete;
    Buffer(Buffer &&other) noexcept : m_raw(std::exchange(other.m_raw, nullptr)) {}
    Buffer &operator=(Buffer &&other) noexcept {
        if (this != &other) {
            ade_buffer_free(m_raw);
            m_raw = std::exchange(other.m_raw, nullptr);
        }
        return *this;
    }

    explicit operator bool() const { return m_raw != nullptr; }
    QByteArray data() const { return bytes(ade_buffer_bytes(m_raw)); }

private:
    AdeBuffer *m_raw = nullptr;
};

// A dataset of datfiles, loaded once for the session.
//
// Loading 88,921 entries takes about 140 ms, which is why the window holds one
// rather than consulting the dataset per image: paid at startup, spent on
// every disk opened afterwards (F-013).
class Catalogue {
public:
    Catalogue() = default;
    explicit Catalogue(AdeCatalogue *raw) : m_raw(raw) {}
    ~Catalogue() { ade_catalogue_free(m_raw); }

    Catalogue(const Catalogue &) = delete;
    Catalogue &operator=(const Catalogue &) = delete;
    Catalogue(Catalogue &&other) noexcept : m_raw(std::exchange(other.m_raw, nullptr)) {}
    Catalogue &operator=(Catalogue &&other) noexcept {
        if (this != &other) {
            ade_catalogue_free(m_raw);
            m_raw = std::exchange(other.m_raw, nullptr);
        }
        return *this;
    }

    // Where a dataset lives, or empty when none is configured — which is the
    // ordinary case and not a failure.
    static QString configuredLocation() {
        char *dir = ade_datfiles_location();
        if (!dir) return {};
        const QString path = QString::fromUtf8(dir);
        ade_string_free(dir);
        return path;
    }

    static Catalogue load(const QString &dir) {
        return Catalogue{ade_catalogue_open(dir.toUtf8().constData())};
    }

    explicit operator bool() const { return m_raw != nullptr; }
    size_t count() const { return ade_catalogue_count(m_raw); }
    const AdeCatalogue *raw() const { return m_raw; }

private:
    AdeCatalogue *m_raw = nullptr;
};

// An open disk image.
class Image {
public:
    Image() = default;
    ~Image() { ade_image_free(m_raw); }

    Image(const Image &) = delete;
    Image &operator=(const Image &) = delete;
    Image(Image &&other) noexcept
        : m_raw(std::exchange(other.m_raw, nullptr)), m_error(other.m_error) {}
    Image &operator=(Image &&other) noexcept {
        if (this != &other) {
            ade_image_free(m_raw);
            m_raw = std::exchange(other.m_raw, nullptr);
            m_error = other.m_error;
        }
        return *this;
    }

    // Returns a closed Image on failure; ask `error()` why.
    // `catalogue` may be null: the image is then simply unnamed, at no cost.
    static Image open(const QString &path, const Catalogue *catalogue = nullptr) {
        Image image;
        const QByteArray utf8 = path.toUtf8();
        image.m_raw = ade_image_open(utf8.constData(),
                                     catalogue ? catalogue->raw() : nullptr, &image.m_error);
        return image;
    }

    explicit operator bool() const { return m_raw != nullptr; }
    AdeResult error() const { return m_error; }

    /// Whether the container is a kind of disk image at all.
    bool recognised() const { return ade_image_recognised(m_raw); }

    QString container() const {
        const char *s = ade_image_container(m_raw);
        return s ? QString::fromLatin1(s) : QString{};
    }
    QString volumeAbsent() const {
        const char *s = ade_image_volume_absent(m_raw);
        return s ? QString::fromLatin1(s) : QString{};
    }
    /// What the disk is: above all, why one with nothing to list has nothing.
    AdeDiskKind kind() const { return ade_image_kind(m_raw); }
    QString kindSummary() const {
        const char *s = ade_image_kind_summary(m_raw);
        return s ? QString::fromUtf8(s) : QString{};
    }
    QString kindExplanation() const {
        const char *s = ade_image_kind_explanation(m_raw);
        return s ? QString::fromUtf8(s) : QString{};
    }
    quint64 size() const { return ade_image_size(m_raw); }
    bool hasVolume() const { return ade_image_has_volume(m_raw); }
    QString volumeName() const { return latin1(ade_image_volume_name(m_raw)); }
    quint32 rootBlock() const { return ade_image_root_block(m_raw); }
    size_t findingCount() const { return ade_image_finding_count(m_raw); }

    /// How full a volume is, from its bitmap (F-039): `partition`'s, or the
    /// image's own or every partition's with ADE_WHOLE_IMAGE.
    AdeUsage usage(quint32 partition = ADE_WHOLE_IMAGE) const {
        return ade_volume_usage(m_raw, partition);
    }
    /// A volume's findings by severity, for a badge (F-039).
    AdeSeverityCounts severityCounts(quint32 partition = ADE_WHOLE_IMAGE) const {
        return ade_severity_counts(m_raw, partition);
    }
    /// Where a link leads, or empty for anything that is not one.
    QString linkTarget(quint32 partition, quint32 block) const {
        char *raw = ade_link_target(m_raw, partition, block);
        if (!raw) return {};
        const QString out = QString::fromUtf8(raw);
        ade_string_free(raw);
        return out;
    }
    /// The Workbench icon in the `.info` file at `block`, drawn in its pixels'
    /// true shape — twice as tall as wide on a high-resolution screen — with
    /// pen 0 transparent (F-039). Null when it is not an icon with an image.
    QImage iconImage(quint32 partition, quint32 block) const {
        AdeIconImage *raw = ade_icon_image_open(m_raw, partition, block);
        if (!raw) return {};
        uint32_t width = 0;
        uint32_t height = 0;
        const uint32_t *pixels = ade_icon_image_pixels(raw, &width, &height);
        QImage out;
        if (pixels && width > 0 && height > 0 && width <= 1024 && height <= 1024) {
            out = QImage(reinterpret_cast<const uchar *>(pixels), static_cast<int>(width),
                         static_cast<int>(height), static_cast<int>(width * 4),
                         QImage::Format_ARGB32)
                      .copy();
            uint32_t sw = 1;
            uint32_t sh = 1;
            ade_icon_image_shape(raw, &sw, &sh);
            if (sw > 0 && sh > 0 && (sw != 1 || sh != 1)) {
                out = out.scaled(static_cast<int>(width * sw), static_cast<int>(height * sh));
            }
        }
        ade_icon_image_free(raw);
        return out;
    }
    /// The blocks an entry uses; 0 when it cannot be read.
    quint32 entryBlocks(quint32 partition, quint32 block) const {
        return ade_entry_blocks(m_raw, partition, block);
    }
    // What the dataset called it, decided when it was opened. Empty when no
    // dataset was loaded, or when this disk is not in it.
    QString identified() const { return latin1(ade_image_identified(m_raw)); }

    // The device's partitions, or a closed handle for an image that has none —
    // which is most images, and not a fault.
    Partitions partitions() const { return Partitions{ade_partitions_open(m_raw)}; }

    // Reading takes a partition index, or ADE_WHOLE_IMAGE for an image holding
    // its own volume. A partition is not merely an offset: it carries its own
    // block size and reserved count, and the rootblock is computed from both,
    // so the engine resolves it rather than the GUI adding numbers together.
    Listing list(quint32 partition, quint32 block) const {
        return Listing{ade_dir_open(m_raw, partition, block)};
    }
    // Every entry on the volume, flattened. The engine does the traversal
    // because doing it here would mean reimplementing cycle detection.
    Listing walk(quint32 partition) const { return Listing{ade_walk_open(m_raw, partition)}; }
    Buffer read(quint32 partition, quint32 block) const {
        return Buffer{ade_file_read(m_raw, partition, block)};
    }

    /// Write every file into `dir`. Returns false if nothing could be read.
    ///
    /// `uint64_t` rather than `quint64` across the call: they are the same
    /// width but not the same type here, and Qt's is `long long` where the
    /// ABI's is `long`.
    bool unpack(quint32 partition, const QString &dir, uint64_t *written,
                uint64_t *skipped) const {
        return ade_unpack(m_raw, partition, dir.toLocal8Bit().constData(), written, skipped) ==
               ADE_OK;
    }

    /// What came off each track, or empty for a container that does not know.
    QVector<AdeTrack> surface() const {
        const size_t count = ade_surface_read(m_raw, nullptr, 0);
        QVector<AdeTrack> out(static_cast<int>(count));
        if (count > 0) ade_surface_read(m_raw, out.data(), count);
        return out;
    }

    /// What the disk says it needs, as (claim, evidence) pairs — or one
    /// partition of it.
    QVector<QPair<QString, QString>> specs(quint32 partition = ADE_WHOLE_IMAGE) const {
        QVector<QPair<QString, QString>> out;
        AdeSpecs *raw = ade_specs_open_partition(m_raw, partition);
        if (raw == nullptr) return out;
        const size_t count = ade_specs_count(raw);
        out.reserve(static_cast<int>(count));
        for (size_t i = 0; i < count; ++i) {
            out.append({latin1(ade_specs_what(raw, i)), latin1(ade_specs_because(raw, i))});
        }
        ade_specs_free(raw);
        return out;
    }

    /// Files nothing points at any more (F-030), with the grading that says
    /// how far to believe each one.
    ///
    /// A handle rather than a snapshot, because writing one out needs the
    /// engine to reassemble it from the disk — the front end must not decide
    /// what an OFS data block's payload is.
    class Carve {
      public:
        explicit Carve(AdeCarve *raw) : m_raw(raw) {}
        ~Carve() { ade_carve_free(m_raw); }
        Carve(const Carve &) = delete;
        Carve &operator=(const Carve &) = delete;
        Carve(Carve &&other) noexcept : m_raw(other.m_raw) { other.m_raw = nullptr; }
        Carve &operator=(Carve &&) = delete;

        size_t count() const { return ade_carve_count(m_raw); }
        QString name(size_t i) const { return latin1(ade_carve_name(m_raw, i)); }
        QString partition(size_t i) const { return latin1(ade_carve_partition(m_raw, i)); }
        QString filename(size_t i) const { return latin1(ade_carve_filename(m_raw, i)); }
        quint32 block(size_t i) const { return ade_carve_block(m_raw, i); }
        /// The directory its header names as its parent (F-039).
        quint32 parent(size_t i) const { return ade_carve_parent(m_raw, i); }
        quint32 size(size_t i) const { return ade_carve_size(m_raw, i); }
        quint32 confirmed(size_t i) const { return ade_carve_confirmed(m_raw, i); }
        AdeEvidence evidence(size_t i) const {
            return static_cast<AdeEvidence>(ade_carve_evidence(m_raw, i));
        }
        bool isDirectory(size_t i) const { return ade_carve_is_directory(m_raw, i); }
        AdeResult write(const Image &image, size_t i, const QString &dir) const {
            // A nested class is a member, so the image's handle is reachable.
            return ade_carve_write(image.m_raw, m_raw, i, dir.toUtf8().constData());
        }

      private:
        AdeCarve *m_raw = nullptr;
    };

    /// Recover what the directory tree no longer reaches.
    /// The whole image's lost headers, or one partition's alone.
    Carve carve(quint32 partition = ADE_WHOLE_IMAGE) const {
        return Carve{ade_carve_open_partition(m_raw, partition)};
    }

    /// Search the image's bytes for text or hex.
    Search find(const char *pattern, bool text = false, bool ignoreCase = false) const {
        return Search{ade_find_open(m_raw, pattern, text, ignoreCase)};
    }

    /// A file's code, if it is an executable; or decoded as a guess when
    /// `raw` asks (F-032).
    Disassembly disassemble(quint32 partition, quint32 block, bool raw) const {
        return takeDisassembly(ade_disasm_open(m_raw, partition, block, raw));
    }
    /// The disk's boot code.
    Disassembly bootCode() const { return takeDisassembly(ade_disasm_bootblock(m_raw)); }
    /// A view beside a program's listing: its functions, references, calls
    /// or source (D-021). The lines are the view's text.
    Disassembly codeView(quint32 partition, quint32 block, AdeAsmView view) const {
        return takeDisassembly(ade_disasm_view(m_raw, partition, block, view));
    }
    /// The control flow of the function the listing line at `offset` is in:
    /// of the file at `block`, or of the boot code for block 0.
    Graph flowGraph(quint32 partition, quint32 block, quint64 offset) const {
        return takeGraph(ade_disasm_flow_graph(m_raw, partition, block, offset));
    }
    /// Who calls whom, as `flowGraph` chooses the program.
    Graph callGraph(quint32 partition, quint32 block) const {
        return takeGraph(ade_disasm_call_graph(m_raw, partition, block));
    }
    /// What the file at `block` is (an `AdeFileKind`), for its icon.
    quint32 fileKind(quint32 partition, quint32 block) const {
        return ade_file_kind(m_raw, partition, block);
    }
    /// What the file at `block` is, and in words that may say more than its
    /// kind's name — which packer, which IFF type (F-040). One read.
    QPair<quint32, QString> identify(quint32 partition, quint32 block) const {
        char words[128] = {};
        const quint32 kind = ade_file_identify(m_raw, partition, block, words, sizeof words);
        return {kind, QString::fromUtf8(words)};
    }
    /// A program's runs, for the bar beside its listing.
    QVector<SegmentBar::Run> segments(quint32 partition, quint32 block) const {
        return takeSegments(ade_disasm_segments(m_raw, partition, block));
    }
    /// The boot code's runs.
    QVector<SegmentBar::Run> bootSegments() const {
        return takeSegments(ade_disasm_bootblock_segments(m_raw));
    }
    /// The blocks the health report finds wrong, as the disk now stands: the
    /// whole image's, or one partition's in its own numbering.
    DiskDamage damage(quint32 partition = ADE_WHOLE_IMAGE) const {
        DiskDamage out;
        AdeDamage *raw = ade_image_damage(m_raw, partition);
        if (!raw) return out;
        const size_t count = ade_damage_count(raw);
        out.blocks.reserve(static_cast<int>(count));
        for (size_t i = 0; i < count; ++i) {
            AdeDamagedBlock b{};
            if (ade_damage_get(raw, i, &b) == ADE_OK) out.blocks.append({b.block, int(b.kind)});
        }
        out.counts = ade_damage_counts(raw);
        ade_damage_free(raw);
        return out;
    }
    /// The same views of the boot code; it has no source.
    Disassembly bootView(AdeAsmView view) const {
        return takeDisassembly(ade_disasm_bootblock_view(m_raw, view));
    }

    /// What a file says, in words, if ADE recognises it (F-033).
    Decoded decode(quint32 partition, quint32 block) const {
        return takeDecoded(ade_decoded_open(m_raw, partition, block));
    }

    /// Raw bytes of the mounted image, for a hex view of the disk itself.
    Buffer readRange(quint64 offset, quint64 length) const {
        return Buffer{ade_image_read(m_raw, offset, length)};
    }

    /// What occupies each block, as runs. Empty when the map is unavailable —
    /// which is not a failure to report: an image whose regions are unknown
    /// still shows its bytes, just without the colour.
    ///
    /// With a partition index, that partition alone: its own blocks, offsets
    /// from its start.
    QVector<HexRegion> regions(quint32 partition = ADE_WHOLE_IMAGE) const {
        QVector<HexRegion> out;
        AdeLayout *layout = ade_layout_open(m_raw, partition);
        if (layout == nullptr) return out;
        const size_t count = ade_layout_count(layout);
        out.reserve(static_cast<int>(count));
        for (size_t i = 0; i < count; ++i) {
            AdeSpan span;
            if (ade_layout_span(layout, i, &span) != ADE_OK) continue;
            out.append(HexRegion{span.offset, span.offset + span.length,
                                 static_cast<int>(span.region), span.owner_block,
                                 latin1(span.owner)});
        }
        ade_layout_free(layout);
        return out;
    }

    // Writing into the disk (D-018). Every edit changes the open image in
    // memory; nothing reaches a file until saveAs, which never writes over the
    // file it was opened from. An edit invalidates strings borrowed from the
    // image — volumeName() and the rest are re-read, never cached. Each takes
    // the partition it is made in, as the reading calls do: ADE_WHOLE_IMAGE
    // for a disk that is its own volume, and block numbers are that
    // partition's.
    EditResult makeDir(quint32 partition, quint32 parent, const QByteArray &name) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_edit_mkdir(m_raw, partition, parent, view(name), &r.block, &why);
        r.message = take(why);
        return r;
    }
    // A hard link called `name` in the folder at `parent`, to `object`.
    EditResult makeLink(quint32 partition, quint32 object, quint32 parent, const QByteArray &name) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_edit_link(m_raw, partition, object, parent, view(name), &r.block, &why);
        r.message = take(why);
        return r;
    }
    EditResult addFile(quint32 partition, quint32 parent, const QByteArray &name, const QByteArray &data) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_edit_add_file(m_raw, partition, parent, view(name), view(data), &r.block, &why);
        r.message = take(why);
        return r;
    }
    // `all` deletes a folder with everything in it, as one undo step.
    EditResult deleteEntry(quint32 partition, quint32 block, bool all) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_edit_delete(m_raw, partition, block, all, &why);
        r.message = take(why);
        r.block = block;
        return r;
    }
    // F-012: put back a deleted entry, by its header's block as carve lists it.
    EditResult undeleteEntry(quint32 partition, quint32 block) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_edit_undelete(m_raw, partition, block, &why);
        r.message = take(why);
        r.block = block;
        return r;
    }
    EditResult renameEntry(quint32 partition, quint32 block, const QByteArray &name) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_edit_rename(m_raw, partition, block, view(name), &why);
        r.message = take(why);
        r.block = block;
        return r;
    }
    EditResult moveEntry(quint32 partition, quint32 block, quint32 to) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_edit_move(m_raw, partition, block, to, &why);
        r.message = take(why);
        r.block = block;
        return r;
    }
    /// Quick-format in place; an empty `name` keeps the old one.
    EditResult format(quint32 partition, const QByteArray &name) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_edit_format(m_raw, partition, view(name), &why);
        r.message = take(why);
        return r;
    }
    /// Quick-format as another filesystem, `type` being one of
    /// ade_create_type_name's; on a hard disk the partition's table entry
    /// changes with it.
    EditResult formatAs(quint32 partition, const QByteArray &name, const QByteArray &type) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_edit_format_as(m_raw, partition, view(name), type.constData(), &why);
        r.message = take(why);
        return r;
    }

    // Editing a hard disk's partition table (F-038). Partitions are by index,
    // and an edit can change which partition an index means: read the table
    // again after one.
    /// Add a partition; `megabytes` 0 takes the largest unused run. On
    /// success `block` is its index.
    EditResult addPartition(const QByteArray &drive, quint32 megabytes, const QByteArray &type,
                            const QByteArray &volume, quint32 blockSize = 512) {
        const AdePartitionSpec spec{drive.constData(), megabytes,
                                    type.isEmpty() ? nullptr : type.constData(),
                                    volume.isEmpty() ? nullptr : volume.constData()};
        EditResult r;
        char *why = nullptr;
        r.code = ade_partition_add_blocks(m_raw, &spec, blockSize, &r.block, &why);
        r.message = take(why);
        return r;
    }
    /// Add a partition holding the volume in the image file at `path`, byte
    /// for byte. On success `message` is what to know of it, perhaps nothing.
    EditResult importPartition(const QByteArray &drive, const QString &path) {
        EditResult r;
        char *report = nullptr;
        char *why = nullptr;
        r.code = ade_partition_import(m_raw, drive.constData(), path.toUtf8().constData(),
                                      &r.block, &report, &why);
        const QString said = take(report);
        const QString refused = take(why);
        r.message = r.ok() ? said : refused;
        return r;
    }
    /// Copy a partition out to a hardfile, or an HDZ; nothing here changes.
    /// On success `message` is what a reader of it should know.
    EditResult exportPartition(quint32 partition, const QString &path, bool compressed) const {
        EditResult r;
        char *report = nullptr;
        char *why = nullptr;
        r.code = ade_partition_export(m_raw, partition, path.toUtf8().constData(), compressed,
                                      &report, &why);
        const QString said = take(report);
        const QString refused = take(why);
        r.message = r.ok() ? said : refused;
        return r;
    }
    /// Make a new partitioned disk of this image's volume, as `drive`.
    EditResult volumeToDisk(const QByteArray &drive, const QString &path, bool compressed) const {
        EditResult r;
        char *report = nullptr;
        char *why = nullptr;
        r.code = ade_volume_to_disk(m_raw, drive.constData(), path.toUtf8().constData(),
                                    compressed, &report, &why);
        const QString said = take(report);
        const QString refused = take(why);
        r.message = r.ok() ? said : refused;
        return r;
    }
    /// Grow a partition into the unused space after it; `megabytes` 0 takes
    /// all of it.
    EditResult growPartition(quint32 partition, quint32 megabytes) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_partition_grow(m_raw, partition, megabytes, &why);
        r.message = take(why);
        return r;
    }
    EditResult deletePartition(quint32 partition) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_partition_delete(m_raw, partition, &why);
        r.message = take(why);
        return r;
    }
    EditResult renamePartition(quint32 partition, const QByteArray &drive) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_partition_rename(m_raw, partition, drive.constData(), &why);
        r.message = take(why);
        return r;
    }
    EditResult setPartitionBoot(quint32 partition, bool bootable, int priority) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_partition_set_boot(m_raw, partition, bootable, priority, &why);
        r.message = take(why);
        return r;
    }
    /// Zero file slack, free blocks or both. On success `message` is the
    /// report; otherwise why not.
    EditResult wipe(quint32 partition, bool slack, bool free) {
        EditResult r;
        char *report = nullptr;
        char *why = nullptr;
        r.code = ade_edit_wipe(m_raw, partition, slack, free, &report, &why);
        const QString said = take(report);
        const QString refused = take(why);
        r.message = r.ok() ? said : refused;
        return r;
    }
    /// Repair the bitmap and misfiled entries (F-034). On success `message`
    /// is the report, a line per thing done or left; otherwise why not.
    EditResult repair(quint32 partition, bool freeOrphans) {
        EditResult r;
        char *report = nullptr;
        char *why = nullptr;
        r.code = ade_edit_repair(m_raw, partition, freeOrphans, &report, &why);
        const QString said = take(report);
        const QString refused = take(why);
        r.message = r.ok() ? said : refused;
        return r;
    }
    /// On a volume with no files, how many blocks the bitmap marks free hold
    /// data — usually a game its own loader reads (IMP-019). While it is not
    /// zero, ADE refuses to write a file or folder or wipe free blocks until
    /// allowOverwritingFreeData() is called. Each is about `partition` — the
    /// one an edit is about to go to — and allowing it for one partition does
    /// not allow it for another (IMP-024).
    size_t freeBlocksHoldingData(quint32 partition) {
        return ade_image_free_blocks_holding_data(m_raw, partition);
    }
    void allowOverwritingFreeData(quint32 partition) {
        ade_edit_allow_overwriting_free_data(m_raw, partition);
    }
    bool isModified() const { return ade_image_is_modified(m_raw); }
    bool canUndo() const { return ade_edit_can_undo(m_raw); }
    bool canRedo() const { return ade_edit_can_redo(m_raw); }
    bool undo() { return ade_edit_undo(m_raw) == ADE_OK; }
    // Edits between these undo as one step (IMP-014).
    void beginGroup() { ade_edit_group_begin(m_raw); }
    void endGroup() { ade_edit_group_end(m_raw); }
    bool redo() { return ade_edit_redo(m_raw) == ADE_OK; }
    EditResult saveAs(const QString &path) {
        EditResult r;
        char *why = nullptr;
        r.code = ade_image_save_as(m_raw, path.toUtf8().constData(), &why);
        r.message = take(why);
        return r;
    }
    EditResult save() {
        EditResult r;
        char *why = nullptr;
        r.code = ade_image_save(m_raw, &why);
        r.message = take(why);
        return r;
    }
    /// Save over the file the image was opened from (D-020). `backup`
    /// receives the path of the copy kept of the original, when this save
    /// made one.
    EditResult saveOver(bool keepBackup, QString *backup) {
        EditResult r;
        char *why = nullptr;
        char *kept = nullptr;
        r.code = ade_image_save_over(m_raw, keepBackup, &kept, &why);
        r.message = take(why);
        if (backup) *backup = take(kept);
        else take(kept);
        return r;
    }
    /// Where save() would write, or empty before any Save As.
    QString saveDestination() const { return take(ade_image_save_destination(m_raw)); }

    /// Name the place a listing line stands for, or comment on it (D-022):
    /// the line at `offset` of the file at `block`, or of the boot code for
    /// block 0. Empty text clears. The reason it was refused, or empty.
    QString annotate(quint32 partition, quint32 block, quint64 offset, const QString &text,
                     bool comment) const {
        const QByteArray utf8 = text.toUtf8();
        char *message = nullptr;
        const AdeResult result =
            comment ? ade_project_set_comment(m_raw, partition, block, offset, view(utf8),
                                              &message)
                    : ade_project_set_name(m_raw, partition, block, offset, view(utf8),
                                           &message);
        const QString why = take(message);
        if (result == ADE_OK) return {};
        return why.isEmpty() ? QStringLiteral("refused") : why;
    }

private:
    static AdeBytes view(const QByteArray &b) {
        return AdeBytes{reinterpret_cast<const uint8_t *>(b.constData()),
                        static_cast<size_t>(b.size())};
    }
    /// A string ADE allocated, copied and freed.
    static QString take(char *text) {
        if (!text) return {};
        const QString out = QString::fromUtf8(text);
        ade_string_free(text);
        return out;
    }

    AdeImage *m_raw = nullptr;
    AdeResult m_error = ADE_OK;
};

}  // namespace ade
