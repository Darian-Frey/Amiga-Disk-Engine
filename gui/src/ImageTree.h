// A tree that can drag files out of a disk image (F-004).
//
// Dragging to a file manager means offering `text/uri-list`, which means the
// file has to exist somewhere first. So the bytes are extracted to a temporary
// file at the moment the drag starts — not before, because most selections are
// never dragged anywhere.

#pragma once

#include <QTreeWidget>

#include <QDropEvent>
#include <QStyledItemDelegate>
#include <QUrl>

#include <functional>

/// How a row asks to be drawn (F-039). The tree knows nothing about disks;
/// the window says, through these, which part of a row is its name and
/// which column holds protection flags.
namespace treerow {
/// On a disk or partition row: how many characters of its text are its name,
/// drawn bold; the rest — container, volume, size — is drawn quieter.
constexpr int RoleNameLength = Qt::UserRole + 20;
/// On a disk row: it has edits no save has captured, marked before its name.
constexpr int RoleModified = Qt::UserRole + 21;
/// On a disk or partition row: `[used, blocks]` of its bitmap, drawn as a
/// thin bar at the row's end.
constexpr int RoleUsage = Qt::UserRole + 22;
/// The width a row's space bar takes, and the gap before it.
constexpr int UsageBarWidth = 44;
constexpr int UsageBarGap = 8;
/// The column whose `hsparwed` flags are drawn with the unset ones dimmed.
constexpr int ProtectionColumn = 3;
}  // namespace treerow

/// Draws a row's name bold and its details quieter, an unsaved disk's mark,
/// and protection flags with the unset ones dimmed. Every other cell is the
/// style's own.
class TreeRowDelegate : public QStyledItemDelegate {
    Q_OBJECT

public:
    using QStyledItemDelegate::QStyledItemDelegate;
    void paint(QPainter *painter, const QStyleOptionViewItem &option,
               const QModelIndex &index) const override;

    /// What is quieter than `ink` on `ground`: the two mixed, so it holds in
    /// a light theme and a dark one alike.
    static QColor quiet(const QColor &ink, const QColor &ground);
};

class ImageTree : public QTreeWidget {
    Q_OBJECT

public:
    using Extractor = std::function<QByteArray(QTreeWidgetItem *)>;

    explicit ImageTree(QWidget *parent = nullptr);

    // How to get a file's bytes. Set by the window, which owns the images —
    // the tree deliberately knows nothing about them.
    void setExtractor(Extractor extractor) { m_extractor = std::move(extractor); }

    /// What an empty tree says: how to open a disk.
    static QString emptyHint();

    // Public, unlike the base class's, so a test can ask what a drag would
    // carry without having to stage a real one through the window system.
    QMimeData *mimeData(const QList<QTreeWidgetItem *> &items) const override;

    // Accept files dropped *onto* the tree, and say which row they landed on.
    // Off by default: the search results take no drops.
    void setAcceptsFiles(bool accept);

    // Whether a drag from `source` carrying `mime` would be taken: files from
    // somewhere other than this tree, or rows dragged within it. A drag that
    // began here is never taken as files — let go a pixel from where it
    // started, it would copy itself back in — but as rows, which the window
    // may move. Public because a test cannot give a drop a source without
    // starting a real drag through the window system.
    bool wouldAccept(const QObject *source, const QMimeData *mime) const;

    // The format a drag that began in this tree carries, so a drop can tell
    // rows being moved from files being copied.
    static QString rowsFormat() { return QStringLiteral("application/x-ade-rows"); }

signals:
    // Host files dropped onto `target`, or onto empty space when it is null.
    // The window decides what that means — copy them onto a disk, or open
    // them as disks — because the tree knows nothing about images.
    void filesDropped(QTreeWidgetItem *target, const QList<QUrl> &urls);
    // Rows of this tree dragged onto `target`. The window decides what that
    // means, which within one disk is a move.
    void rowsDropped(QTreeWidgetItem *target, const QList<QTreeWidgetItem *> &rows);

protected:
    void paintEvent(QPaintEvent *event) override;
    void dragEnterEvent(QDragEnterEvent *event) override;
    void dragMoveEvent(QDragMoveEvent *event) override;
    void dropEvent(QDropEvent *event) override;

private:
    bool wants(const QDropEvent *event) const {
        return wouldAccept(event->source(), event->mimeData());
    }

    bool m_acceptsFiles = false;
    Extractor m_extractor;
};
