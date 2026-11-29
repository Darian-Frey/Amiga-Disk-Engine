#pragma once

// A picture of what occupies a disk (F-027), over the map F-022 already builds.
//
// The hex pane answers "what is at this offset" one screen at a time. A grid of
// blocks answers "where did the space go" at a glance, which is the question a
// health report gives numbers for and a dump never gets to.

#include "HexView.h"

#include <ade.h>

#include <QVector>

#include <algorithm>
#include <QWidget>

class MapView : public QWidget {
    Q_OBJECT

public:
    explicit MapView(QWidget *parent = nullptr);

    /// Show `spans` covering `blocks` blocks of `blockSize` bytes.
    ///
    /// The spans must tile with no gaps, which is what `ade_layout_open`
    /// guarantees — a hole would be a cell painted in no colour at all, which
    /// reads as free space rather than as missing information.
    void setMap(const QVector<HexRegion> &spans, quint64 blocks, quint32 blockSize);
    void clear();

    /// Pick out the blocks belonging to one directory entry, or none for 0.
    ///
    /// Selecting a file in the tree and seeing where it actually lives is the
    /// thing this view can do that no listing can: a file's blocks are
    /// scattered wherever the bitmap had room, and "fragmented" stops being an
    /// abstraction the moment it is drawn.
    void highlightOwner(quint32 ownerBlock);

    /// Mark the blocks the health report finds wrong, each with an
    /// `AdeDamageKind`, drawn over their regions, hatched.
    void setDamage(const QVector<QPair<quint32, int>> &blocks);
    /// The colour a kind of damage is drawn in.
    static QColor damageColourFor(const QPalette &palette, int kind);

    /// How many blocks it maps, how large each is, and how many the
    /// highlighted entry owns — what a test can ask of a picture.
    quint64 blockCount() const { return static_cast<quint64>(m_region.size()); }
    quint32 blockSize() const { return m_blockSize; }
    quint64 highlightedBlocks() const {
        if (m_highlight == 0) return 0;
        return static_cast<quint64>(std::count(m_owner.cbegin(), m_owner.cend(), m_highlight));
    }
    /// How many blocks are marked damaged.
    quint64 damagedBlocks() const {
        return static_cast<quint64>(
            std::count_if(m_damage.cbegin(), m_damage.cend(), [](qint8 d) { return d >= 0; }));
    }

    /// The colour a region is drawn in.
    ///
    /// **Files are coloured here, unlike in the hex pane.** There the tint sits
    /// under text being read, so colouring the four fifths of a disk that hold
    /// file data would colour everything and distinguish nothing. Here every
    /// cell *is* a block and the whole question is where the space went, so
    /// leaving files blank would leave the map empty.
    static QColor colourFor(const QPalette &palette, int region);

signals:
    /// A block was clicked.
    void blockChosen(quint64 block);

protected:
    void paintEvent(QPaintEvent *event) override;
    void mousePressEvent(QMouseEvent *event) override;
    bool event(QEvent *event) override;

private:
    /// Where a cell sits, and what it covers.
    struct Grid {
        int cell = 0;            ///< pixels per side
        int columns = 0;
        int rows = 0;
        quint64 blocksPerCell = 1;  ///< above 1 on a disk with more blocks than cells
    };

    Grid grid() const;
    /// The block a viewport point falls on, or `blocks()` past the end.
    quint64 blockAt(const QPoint &where) const;
    /// What to say about a block.
    QString describe(quint64 block) const;

    /// One region code per block, and the owning entry per block.
    QVector<quint8> m_region;
    /// The worst damage per block, -1 for none.
    QVector<qint8> m_damage;
    QVector<quint32> m_owner;
    QVector<QString> m_paths;   ///< owner path per block, empty where none
    quint32 m_blockSize = 512;
    quint32 m_highlight = 0;
};
