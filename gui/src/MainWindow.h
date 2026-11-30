// The main window (F-004): a directory tree, a hex view, a preview, and
// search across every image that is open.
#pragma once

#include "Image.h"
#include "SoundPlayer.h"

#include <QMainWindow>
#include <QSet>

#include <functional>
#include <memory>
#include <utility>
#include <vector>

class ImageTree;
class QAction;
class QLabel;
class QComboBox;
class SegmentBar;
class QToolButton;
class QLineEdit;
class QPushButton;
class QCheckBox;
class QTimer;
class QSlider;
class QLabel;
/// How the tree stores what each row stands for.
///
/// In the header rather than beside the window's implementation because the
/// tests read them: a test that checks the right row was marked has to ask the
/// row which block it is, and a second copy of `Qt::UserRole + 1` in the test
/// is a copy that can drift.
namespace tree {
/// Columns in the tree.
enum Column {
    ColName = 0,
    ColSize,
    ColDate,
    ColProtection,
    ColKind,
    ColBlocks,
    ColComment,
    ColumnCount
};

// Which block an item stands for, and whether it is a directory.
constexpr int RoleBlock = Qt::UserRole + 1;
constexpr int RoleIsDir = Qt::UserRole + 2;
constexpr int RolePopulated = Qt::UserRole + 3;
// Which open image an item belongs to. Every item carries it, so a click in
// the tree or in the search results knows which disk it means.
constexpr int RoleImage = Qt::UserRole + 4;
// Which partition of that image, or ADE_WHOLE_IMAGE for one that holds its own
// volume. Carried by every item for the same reason: a block number means
// nothing without the volume it belongs to, and on a hard disk the same number
// is a different block in every partition.
constexpr int RolePartition = Qt::UserRole + 5;
/// Where in the image a content-search hit was found. Only search-result rows
/// carry it; its absence is what tells a click that the row is a file rather
/// than an offset.
constexpr int RoleOffset = Qt::UserRole + 6;
/// A file's size in bytes, as a number, whatever its cell says: the cell
/// reads "2.9 KB", and sorting by it must not sort the words (F-039).
constexpr int RoleSize = Qt::UserRole + 7;
/// A datestamp as one number, ticks since 1978, for sorting by date.
constexpr int RoleDate = Qt::UserRole + 8;
/// Where a disk, partition or note row stands among its siblings: kept
/// whatever column the tree is sorted by.
constexpr int RoleOrder = Qt::UserRole + 9;
/// A `.info` file whose own Workbench icon is still to be drawn in place of
/// the theme's (F-039): drawn when its row is on screen.
constexpr int RoleIconPending = Qt::UserRole + 10;
/// A deleted file or folder shown in its folder (F-039): greyed, never an
/// edit's target, put back from its right-click menu.
constexpr int RoleDeleted = Qt::UserRole + 11;
/// A row whose name matches what is typed in the search box (F-039).
constexpr int RoleMatch = Qt::UserRole + 12;
}  // namespace tree

class MapView;
class HexPane;
class QTextBrowser;
class QPlainTextEdit;
class QTabWidget;
class QTreeWidgetItem;

class MainWindow : public QMainWindow {
    Q_OBJECT

public:
    explicit MainWindow(QWidget *parent = nullptr);
    ~MainWindow() override;

    // Open an image, adding it to whatever is already loaded. Failure is
    // reported through `errorOccurred` rather than shown here.
    void openImage(const QString &path);

    /// The About box's heading and its detail, as rich text.
    ///
    /// Public and static so a test can read what the box would say without
    /// opening it: `QMessageBox::exec` blocks, and a test that has to dismiss a
    /// modal dialog to check its contents is a test that hangs the suite the
    /// day the dialog changes.
    static QString aboutTitle();
    static QString aboutDetail();

private slots:
    void showSurface();
    void recoverLostFiles();
    void showSpecs();
    void newDisk();
    void extractAll();
    void showAbout();
    void updateSearchHint();
    void searchContents(const QString &query);

public:

    // Close every open image. Asks first if any has unsaved edits, and returns
    // false — closing nothing — if the answer is no.
    bool closeAll();

    /// One row of a partition table as Disk ▸ Partitions ▸ Partition table…
    /// shows it: the partition's index, or TableOwn for the cylinders the
    /// table keeps for itself and Unused for a run of unused space; and its
    /// cells — drive, volume, filesystem, cylinders, size, blocks, boot.
    struct TableRow {
        static constexpr int TableOwn = -1;
        static constexpr int Unused = -2;
        int partition = Unused;
        QStringList cells;
    };
    /// The partition table of the hard disk `item` is on, in disk order: a
    /// row per partition and per run of unused space. Empty for a disk with
    /// no partition table.
    QVector<TableRow> partitionTable(const QTreeWidgetItem *item) const;
    /// Show deleted files in their folders, or stop (F-039) — what View ▸
    /// Show deleted files does.
    void setShowDeleted(bool shown);
    /// Put the deleted file or folder a row shows back where it was — what
    /// its right-click menu does. False when it is not such a row, or could
    /// not be put back.
    bool putBackRow(QTreeWidgetItem *item);
    /// Show or hide one of the tree's columns, remembering the choice
    /// (F-039) — what the header's menu does.
    void setColumnShown(int column, bool shown);

    // --- Writing into a disk (D-018) --------------------------------------
    //
    // Public, and free of dialogs, so the tests can drive them: the menu
    // actions and the drop handler only ask for names and paths, then call
    // these.

    /// Copy host files and folders onto the disk `target` belongs to: into
    /// `target` itself when it is a directory or the disk's own row, beside it
    /// when it is a file. Folders are copied with everything in them. Returns
    /// how many entries were made; anything refused is reported through
    /// `errorOccurred`, all of it in one message.
    int addFiles(QTreeWidgetItem *target, const QStringList &paths);
    /// Make a directory, placed as `addFiles` places things.
    bool makeFolder(QTreeWidgetItem *target, const QString &name);
    /// Name the place line `line` of the Assembly listing stands for, or
    /// comment on it (D-022); empty text clears. Kept in the user's projects
    /// folder, never in the image. A refusal goes to `errorOccurred`.
    bool annotateAssemblyLine(int line, const QString &text, bool comment);
    /// Draw the control flow of the function line `line` of the Assembly
    /// listing is in, or (with `calls`) the program's call graph, in a window
    /// of its own beside the listing. Whether there was one to draw.
    bool drawAssemblyGraph(int line, bool calls);
    /// Delete the entry `item` is: a file, or a folder with everything in it.
    /// A folder that holds anything is deleted only if the delete
    /// confirmation agrees. Undo brings it back until the disk is saved.
    bool deleteItem(QTreeWidgetItem *item);
    /// Rename the entry `item` is, in the folder it is in.
    bool renameItem(QTreeWidgetItem *item, const QString &name);
    /// Put back the deleted entries whose headers are at `blocks`, on the
    /// disk `item` belongs to (F-012), as one step for Undo. Tried until
    /// nothing more goes back, so a folder is put back before what was in
    /// it whatever the order. Returns what happened, refusals with their
    /// reasons — also shown in the status bar.
    QString putBackDeleted(QTreeWidgetItem *item, const QVector<quint32> &blocks);
    /// As above, each entry by its partition and block — on a hard disk the
    /// same block number is a different block in every partition.
    QString putBackEntries(QTreeWidgetItem *item,
                           const QVector<QPair<quint32, quint32>> &entries);
    /// Make a hard link called `name`, beside the entry `item` is, to it — as
    /// AmigaDOS's `MakeLink … HARD` does. The link can be moved like any
    /// entry; deleting the original promotes it, as on an Amiga.
    bool makeLinkTo(QTreeWidgetItem *item, const QString &name);
    /// Repair the disk `item` belongs to (F-034): its bitmap, and entries
    /// filed under the wrong hash slot, as one step for Undo. Blocks nothing
    /// reaches stay marked used. Returns the report — also sent through
    /// `reported` — or an empty string when the repair was refused, which is
    /// reported through `errorOccurred`.
    QString repairDisk(QTreeWidgetItem *item);
    /// Move `rows` into the folder `target` is, or is in — the disk's root
    /// for the disk's own row — as one step for Undo. Only within one disk:
    /// between two it would be a copy. Returns how many moved; anything
    /// refused is reported through `errorOccurred`, all of it in one message.
    int moveItems(QTreeWidgetItem *target, const QList<QTreeWidgetItem *> &rows);
    /// Quick-format the disk `item` belongs to, in place, under `name` —
    /// empty keeps the old one. Undo brings everything back until saved.
    bool formatDisk(QTreeWidgetItem *item, const QString &name);
    /// As formatDisk, as another filesystem: `type` is one of the engine's
    /// type names (ffs-intl), and empty keeps the one it has. On a hard disk
    /// the partition's table entry changes with its bootblock.
    bool formatDiskAs(QTreeWidgetItem *item, const QString &name, const QString &type);

    // Editing a hard disk's partition table (F-038, D-024). Each is an edit
    // like any other: undoable, and saved only when the disk is saved.
    /// Add a partition to the disk `item` belongs to, in the first unused
    /// cylinders that hold `megabytes` (0: the largest unused run), formatted
    /// as `type` and named `volume` (empty: the drive name).
    bool addPartition(QTreeWidgetItem *item, const QString &drive, quint32 megabytes,
                      const QString &type, const QString &volume, quint32 blockSize = 512);
    /// Rename the drive of the partition `item` is in.
    bool renamePartition(QTreeWidgetItem *item, const QString &drive);
    /// Mark the partition `item` is in bootable at `priority`, or not.
    bool setPartitionBoot(QTreeWidgetItem *item, bool bootable, int priority);
    /// Add a partition to the disk `item` belongs to holding the volume in
    /// the image file at `path`, byte for byte.
    bool importPartition(QTreeWidgetItem *item, const QString &drive, const QString &path);
    /// Copy the partition `item` is in out to a new hardfile at `path` — an
    /// HDZ if it is named one. Not an edit: nothing in the disk changes.
    bool exportPartition(QTreeWidgetItem *item, const QString &path);
    /// Make a new partitioned disk at `path` (an HDZ if it is named one) with
    /// the volume of the disk `item` belongs to as `drive`, and open it.
    bool volumeToDisk(QTreeWidgetItem *item, const QString &drive, const QString &path);
    /// Grow the partition `item` is in into the unused space after it, to
    /// `megabytes` in all (0: all of it), and its volume with it.
    bool growPartition(QTreeWidgetItem *item, quint32 megabytes);
    /// Delete the partition `item` is in, and its volume, if the delete
    /// confirmation agrees.
    bool deletePartition(QTreeWidgetItem *item);
    /// Zero file slack, and with `freeBlocks` every free block, on the disk
    /// `item` belongs to. The free-block wipe is made only if the wipe
    /// confirmation agrees. Returns the report, or empty when refused.
    QString wipeDisk(QTreeWidgetItem *item, bool freeBlocks);
    /// Save the disk `item` belongs to as a new file. Never the file it was
    /// opened from; never over another existing file.
    bool saveImageAs(QTreeWidgetItem *item, const QString &path);
    /// Save: to the last Save As destination if there is one; otherwise over
    /// the file the disk was opened from, after asking (D-020), keeping the
    /// original beside it the first time. A disk this window created saves
    /// back to its own file without asking. Returns whether it saved.
    bool saveImage(QTreeWidgetItem *item = nullptr);
    /// Open a disk this window has just created (New disk), so its later
    /// saves go back to its own file.
    void openCreated(const QString &path);
    /// Undo or redo the last edit to the disk the actions act on.
    bool undoEdit();
    bool redoEdit();

    /// How the window asks whether unsaved edits may be thrown away.
    /// Defaults to a message box; a test replaces it, because a modal dialog
    /// blocks until somebody clicks it.
    using Confirm = std::function<bool(const QString &question)>;
    void setDiscardConfirmation(Confirm confirm) { m_confirmDiscard = std::move(confirm); }
    /// How the window asks whether to save over the disk that was opened.
    void setSaveConfirmation(Confirm confirm) { m_confirmSave = std::move(confirm); }
    /// How the window asks before deleting a folder that holds anything.
    void setDeleteConfirmation(Confirm confirm) { m_confirmDelete = std::move(confirm); }
    void setWipeConfirmation(Confirm confirm) { m_confirmWipe = std::move(confirm); }
    /// How the window asks before writing on a disk with no files whose free
    /// blocks hold data (IMP-019).
    void setFreeDataConfirmation(Confirm confirm) { m_confirmFreeData = std::move(confirm); }
    /// Where New disk saves what it makes, given the name it suggests; empty
    /// cancels. Defaults to a file dialog; a test replaces it.
    using ChoosePath = std::function<QString(const QString &suggested)>;
    void setNewDiskPathChooser(ChoosePath choose) { m_chooseNewDiskPath = std::move(choose); }

    /// Where a converted hardfile is saved, given the name it suggests, and
    /// which one is added as a partition; empty cancels. Each defaults to a
    /// file dialog; a test replaces it.
    void setHardfileSaveChooser(ChoosePath choose) { m_chooseHardfileSave = std::move(choose); }
    void setHardfileOpenChooser(ChoosePath choose) { m_chooseHardfileOpen = std::move(choose); }

    // How many images are open. Several can be, which is what makes
    // cross-image search meaningful.
    size_t imageCount() const { return m_images.size(); }

signals:
    // Something went wrong that a person should see.
    //
    // The window does not raise its own dialogs. A modal box blocks until it
    // is clicked, which makes every failure path untestable and, worse, means
    // the window decides how errors are surfaced for every future front end.
    // `main.cpp` connects this to a QMessageBox; the tests connect it to a
    // list, and so can check that failures are reported at all.
    void errorOccurred(const QString &message);
    // A result a person asked for and should read, which is not a failure:
    // what a repair did. Connected as `errorOccurred` is, for the same reason.
    void reported(const QString &title, const QString &message);

protected:
    void closeEvent(QCloseEvent *event) override;
    void dragEnterEvent(QDragEnterEvent *event) override;
    void dropEvent(QDropEvent *event) override;

private slots:
    void chooseImage();
    void save();
    void saveAs();
    void newFolder();
    void deleteSelected();
    void renameSelected();
    void repairSelected();
    void formatSelected();
    void wipeSlackSelected();
    void wipeFreeSelected();
    void addPartitionSelected();
    void renamePartitionSelected();
    void bootPartitionSelected();
    void deletePartitionSelected();
    void growPartitionSelected();
    void showPartitionTable();
    void importPartitionSelected();
    void exportPartitionSelected();
    void volumeToDiskSelected();
    void filesDropped(QTreeWidgetItem *target, const QList<QUrl> &urls);
    void extractSelected();
    void search();

private:
    // One open image and where it came from.
    struct Open {
        ade::Image image;
        QString path;
        QString name;
        size_t index = 0;
        /// Made by this window's New disk: its file is ADE's own, so Save
        /// writes back to it without asking and without a backup (D-020).
        bool createdHere = false;
        /// Where the original was kept the first time Save wrote over it.
        QString backup;
        /// The partitions — ADE_WHOLE_IMAGE for a disk that is its own
        /// volume — where the person said yes to writing over free blocks
        /// that hold data (IMP-019); asked once each for as long as the disk
        /// is open, since one partition's answer is not another's (IMP-024).
        QSet<quint32> freeDataAllowed;
        /// Workbench icons drawn so far, by partition and block, until an
        /// edit changes the disk (F-039).
        QHash<QPair<quint32, quint32>, QIcon> icons;
        /// What carving found, while deleted files are shown, until an edit
        /// changes the disk (F-039).
        struct Deleted {
            quint32 partition = ADE_WHOLE_IMAGE;
            quint32 block = 0;
            quint32 parent = 0;
            QString name;
            quint32 size = 0;
            bool folder = false;
            AdeEvidence evidence = ADE_EVIDENCE_HEADER;
        };
        std::optional<QVector<Deleted>> deleted;
    };

    void addImageRoot(Open &open);
    // A disk with nothing to list says why, in a row of its own beneath it,
    // rather than showing an empty tree that reads as a failure to read it.
    static void addKindRow(QTreeWidgetItem *root, const Open &open);
    // The disk row's tooltip: where it came from, what it is, and — for a
    // disk with no volume — the technical reason as well as the plain one.
    static QString rootToolTip(const Open &open);
    // One row per partition of a device, each with its files beneath it.
    void addPartition(QTreeWidgetItem *root, const Open &open, quint32 index,
                      const AdePartition &partition);
    void populate(QTreeWidgetItem *parent, const Open &open, quint32 partition, quint32 block);
    // Every mountable volume of an image, as (partition selector, label). One
    // entry for a floppy, one per mounting partition for a hard disk.
    static std::vector<std::pair<quint32, QString>> volumesOf(const Open &open);
    // Show an entry in the hex and text views, from either tree.
    void showEntry(QTreeWidgetItem *item);
    const Open *imageFor(const QTreeWidgetItem *item) const;
    Open *imageFor(const QTreeWidgetItem *item);
    // The disk Save, Undo and the rest act on: the selection's, else the one
    // last edited, else the only one open.
    Open *editTarget();
    // The directory block `item` stands for, as a place to put things: itself
    // if a directory, its parent if a file, the root for a disk's own row or
    // a partition's. Zero when it is not in a volume ADE can write into — a
    // hard disk's own row among them, whose volumes are in its partitions.
    quint32 directoryFor(const QTreeWidgetItem *item, const Open &open) const;
    // Which partition of `open` an edit on `item` goes to; refused with a
    // message, as false, for a partitioned disk's own row, which is no volume.
    bool partitionFor(const QTreeWidgetItem *item, const Open &open, const QString &doing,
                      quint32 *out);
    // One host path onto the disk, folders recursively, counting what was
    // made and collecting what was refused.
    void addPath(Open &open, quint32 partition, quint32 dir, const QString &path, int depth,
                 int *made, QStringList *refused);
    // Rebuild a disk's rows after it changed, keeping open what was open.
    void reloadImage(Open &open);
    void updateEditActions();
    // Whether unsaved edits may be thrown away: true when there are none.
    bool mayDiscardEdits();
    // A file entry's bytes, or empty for a directory or an unreadable one.
    void showHit(QTreeWidgetItem *item);
    void showWholeDisk(QTreeWidgetItem *item);
    /// Make the map show the disk `item` is on — or the partition, for
    /// anything inside one — if it shows another.
    void mapDiskOf(QTreeWidgetItem *item);
    /// The disk row's name, icon, details and unsaved mark (F-039).
    void decorateDisk(QTreeWidgetItem *root, const Open &open) const;
    /// The header's menu of columns to show.
    void showColumnMenu(const QPoint &where);
    /// Fill the Blocks column for every entry read so far.
    void fillBlocks();
    /// Draw the Workbench icons of the `.info` rows on screen (F-039).
    void drawVisibleIcons();
    /// Add the deleted entries whose parent is folder `block` of `partition`
    /// under `parent` (F-039).
    void addDeletedRows(QTreeWidgetItem *parent, Open &open, quint32 partition, quint32 block);
    /// Mark the rows read so far whose names match the search box (F-039).
    void highlightMatches();
    /// The icon an `.info` file's own picture makes, sized for the tree.
    static QIcon thumbnail(const QImage &picture);
    /// Draw the map of `open`'s disk, or of its partition `partition`.
    void buildMap(const Open &open, quint32 partition = ADE_WHOLE_IMAGE);
    /// Where a partition is on its disk, in bytes, and its block size: the
    /// whole image for ADE_WHOLE_IMAGE, or for an index naming none.
    struct Area {
        quint32 partition = ADE_WHOLE_IMAGE;
        quint64 offset = 0;
        quint64 size = 0;
        quint32 blockSize = 512;
    };
    static Area areaOf(const Open &open, quint32 partition);
    /// The disk's name, and the partition's after it when there is one:
    /// "work.hdf, DH1". What a title or a message names an edit's place by.
    static QString placeName(const Open &open, quint32 partition);
    void showLegend(const QVector<HexRegion> &regions);
    void showMapLegend(const QVector<HexRegion> &regions, const ade::DiskDamage &damage);
    void goToOffset(quint64 offset);
    void markWhatIsOnScreen();
    // Fill the Assembly view for the selection, if it is showing and stale.
    void refreshAssembly();
    // Lay out the listing already decoded, with or without its explanations.
    void renderAssembly();
    /// The selection's listing, or the view `view` names (-1: the
    /// listing); `what` is set to what it is of, `why` to why there is none.
    ade::Disassembly assemblyFor(int view, QString &what, QString &why) const;
    void saveAssembly();
    /// Move the listing to the line holding file offset `offset`.
    void showAssemblyOffset(quint64 offset);
    /// Move the listing to line `line`, remembering where it was for Back.
    void goToAssemblyLine(int line);
    /// Go to the place `name` names; whether there is one. From another
    /// view, the listing is shown first.
    bool goToAssemblyName(const QString &name);
    /// Follow line `line`: to the one place it refers to, or a choice.
    void followAssemblyLine(int line);
    /// Back (-1) or forward (+1) through the places gone to.
    void stepAssemblyHistory(int step);
    /// Say what refers to the line the cursor is on.
    void showAssemblyReferrers();
    /// Find the next line holding the find text.
    void findInAssembly();

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    // Fill the Decoded view for the selection, if it is showing and stale.
    void refreshDecoded();
    void showSongClock();
    /// Play the shown module's song from `seconds` in.
    void seekSong(double seconds);
    static QString clockTime(double seconds);
    // Fill whichever of the hex and text panes is showing and not yet filled
    // for the current selection (IMP-009).
    void fillVisiblePreview();
    void markRow(quint32 block);
    QByteArray contentsOf(QTreeWidgetItem *item) const;
    // One line describing an image: container, volume, size, findings.
    static QString describe(const Open &open);
    void showSummary();
    void clearViews();

    // The dataset, loaded once at startup when one is configured. Images
    // opened afterwards are named as they open (F-013).
    ade::Catalogue m_catalogue;
    std::vector<std::unique_ptr<Open>> m_images;
    // Set while one tree is clearing the other's selection, so that the
    // clearing does not come straight back as a selection change.
    bool m_syncing = false;
    // The entry last shown, from whichever tree. Extraction acts on it, so
    // that a search result extracts as readily as a tree row.
    QTreeWidgetItem *m_selected = nullptr;

    ImageTree *m_tree = nullptr;
    ImageTree *m_results = nullptr;
    HexPane *m_hex = nullptr;
    QComboBox *m_mode = nullptr;
    /// The Hex tab's page, so a search hit can bring it to the front.
    QWidget *m_hexTab = nullptr;
    QLabel *m_legend = nullptr;
    MapView *m_map = nullptr;
    QLabel *m_mapLegend = nullptr;
    QWidget *m_mapTab = nullptr;
    /// The open disk's map, while the whole-disk view is showing it.
    QVector<HexRegion> m_diskRegions;
    /// Polls the scroll position while a whole disk is shown.
    QTimer *m_follow = nullptr;
    /// Gathers scrolling, opening and resizing into one pass over what is
    /// on screen, for the Workbench icons (F-039).
    QTimer *m_icons = nullptr;
    /// Plays a sound the Decoded view shows (F-033).
    SoundPlayer *m_player = nullptr;
    /// The sounds of the file the Decoded view shows, for its Play link.
    QVector<ade::Decoded::Sound> m_sounds;
    /// The shown module's bytes and playing time, for Play the song; and
    /// the clock that says how far into it the song is.
    QByteArray m_song;
    double m_songSeconds = 0;
    QTimer *m_songClock = nullptr;
    /// How far into the song, in the status bar while one plays: a slider
    /// to move about it with, and the time.
    QWidget *m_songBox = nullptr;
    QSlider *m_songPosition = nullptr;
    QLabel *m_songTime = nullptr;
    /// View ▸ Show deleted files.
    QAction *m_showDeleted = nullptr;
    /// Waits for typing to pause before marking the search's matches.
    QTimer *m_matches = nullptr;
    /// The last top line acted on, so a tick that changed nothing costs one
    /// comparison.
    int m_topLine = -1;
    /// Which image and partition the whole-disk view is showing, so a row is
    /// looked up in the disk being scrolled rather than in whichever open
    /// image happens to hold that block number.
    qulonglong m_diskImage = 0;
    quint32 m_diskPartition = ADE_WHOLE_IMAGE;
    /// Which image the map shows, or none. The map belongs to a disk, not to
    /// a row, so selecting a file picks its blocks out on its own disk's map
    /// — built first if the map shows another disk, or none yet.
    static constexpr qulonglong NoMap = ~qulonglong{0};
    qulonglong m_mapImage = NoMap;
    /// And which partition of it, ADE_WHOLE_IMAGE for the disk; and the size
    /// of a cell of it in bytes, the partition's own block size.
    quint32 m_mapPartition = ADE_WHOLE_IMAGE;
    quint32 m_mapBlockSize = 512;
    /// The fixed-width face the tree's dates and protection are drawn in.
    QFont m_fixed;
    /// The column and direction the tree is sorted by (F-039).
    int m_sortColumn = 0;
    Qt::SortOrder m_sortOrder = Qt::AscendingOrder;
    /// The row currently marked as "this is what you are looking at".
    QTreeWidgetItem *m_marked = nullptr;
    QPlainTextEdit *m_text = nullptr;
    QLineEdit *m_query = nullptr;
    QTabWidget *m_views = nullptr;
    QLabel *m_summary = nullptr;
    QAction *m_extract = nullptr;
    QAction *m_extractAll = nullptr;
    QAction *m_carve = nullptr;
    QAction *m_specs = nullptr;
    QAction *m_surface = nullptr;
    /// What the text pane is waiting to show, filled only when its tab is
    /// in front (IMP-009): a whole disk costs it about 130 ms. The hex pane
    /// needs no waiting since it paints only what is on screen (IMP-017).
    struct PendingPreview {
        bool text = false;
        QByteArray bytes;
        /// For a whole disk, read when the tab is shown rather than before.
        const Open *disk = nullptr;
    };
    PendingPreview m_pending;
    /// The Assembly view (F-032).
    QWidget *m_asmTab = nullptr;
    QPlainTextEdit *m_asm = nullptr;
    QLabel *m_asmStatus = nullptr;
    QPushButton *m_asmRaw = nullptr;
    QCheckBox *m_asmExplain = nullptr;
    /// The program to scale beside the listing (F-036).
    SegmentBar *m_asmBar = nullptr;
    /// The window a drawn graph is in.
    QDialog *m_graph = nullptr;
    /// What refers to the cursor's line, and the way back and forward.
    QLabel *m_asmRefs = nullptr;
    QToolButton *m_asmBack = nullptr;
    QToolButton *m_asmForward = nullptr;
    QVector<int> m_asmHistory;
    int m_asmHistoryAt = -1;
    /// Which lines refer to each offset, for the strip.
    QHash<quint64, QVector<int>> m_asmReferrers;
    QString m_asmFind;
    /// A name to go to once the listing is next shown.
    QString m_asmPendingName;
    /// Which view: the listing, or one beside it (D-021).
    QComboBox *m_asmShow = nullptr;
    QPushButton *m_asmSave = nullptr;
    /// The listing on screen, kept so the explanations can be shown or
    /// hidden without decoding again.
    ade::Disassembly m_asmShown;
    QString m_asmWhat;
    /// Whether the view no longer matches the selection.
    bool m_asmStale = true;
    /// Whether the selected file is to be decoded even though it is not a
    /// program. Reset whenever the selection changes.
    bool m_asmForceRaw = false;
    /// The Decoded view (F-033): a recognised file in words.
    QTextBrowser *m_decoded = nullptr;
    bool m_decodedStale = true;
    QAction *m_save = nullptr;
    QAction *m_saveAs = nullptr;
    QAction *m_undo = nullptr;
    QAction *m_redo = nullptr;
    QAction *m_newFolder = nullptr;
    /// The disk most recently edited, which Save and Undo fall back to when
    /// nothing is selected.
    size_t m_lastEdited = static_cast<size_t>(-1);
    Confirm m_confirmDiscard;
    Confirm m_confirmSave;
    Confirm m_confirmDelete;
    QAction *m_delete = nullptr;
    QAction *m_rename = nullptr;
    QAction *m_makeLink = nullptr;
    QAction *m_repair = nullptr;
    QAction *m_format = nullptr;
    QAction *m_wipeSlack = nullptr;
    QAction *m_wipeFree = nullptr;
    QAction *m_addPartition = nullptr;
    QAction *m_renamePartition = nullptr;
    QAction *m_bootPartition = nullptr;
    QAction *m_deletePartition = nullptr;
    QAction *m_growPartition = nullptr;
    QAction *m_importPartition = nullptr;
    QAction *m_exportPartition = nullptr;
    QAction *m_volumeToDisk = nullptr;
    QAction *m_partitionTable = nullptr;
    /// The tree's row for partition `index` of image `image`, or the disk's
    /// own for ADE_WHOLE_IMAGE; null if there is none.
    QTreeWidgetItem *rowFor(qulonglong image, quint32 index) const;
    ChoosePath m_chooseHardfileSave;
    ChoosePath m_chooseHardfileOpen;
    // A name no partition of the disk has yet: DH0, DH1, ...
    static QString freeDriveName(const Open &open);
    QString chooseHardfileSave(const QString &suggested);
    // A table edit's outcome: said, and the disk's rows rebuilt, or why not.
    bool tableEdited(Open &open, const ade::EditResult &r, const QString &done);
    Confirm m_confirmWipe;
    Confirm m_confirmFreeData;
    ChoosePath m_chooseNewDiskPath;

    // Whether `open` may be written to: yes, unless it is a disk with no
    // files whose free blocks hold data and the free-data confirmation says
    // no. A yes is given to the image for as long as it is open (IMP-019).
    bool mayOverwriteFreeData(Open &open, quint32 partition, const QString &doing);
};
