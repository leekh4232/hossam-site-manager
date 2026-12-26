#include "common.h"

#include <QCheckBox>
#include <QCoreApplication>
#include <QDir>
#include <QFileDialog>
#include <QComboBox>
#include <QEvent>
#include <QIntValidator>
#include <QMessageBox>
#include <QMetaObject>
#include <QPainter>
#include <QPlainTextEdit>
#include <QScrollArea>
#include <QScrollBar>
#include <QStyle>

const QString TITLE = QStringLiteral("Hossam Site Manager");
const QString VERSION = QStringLiteral(HSM_VERSION);
const QString GREEN = QStringLiteral("#2aa35e"), RED = QStringLiteral("#e5534b"), ORANGE = QStringLiteral("#d08a1c"),
              GRAY = QStringLiteral("#8b93a1");

bool g_noBackground = false;

namespace detail {
void toGui(const QPointer<QObject> &ctx, std::function<void()> f) {
    QMetaObject::invokeMethod(qApp, [ctx, f] {
        if (ctx)
            f();
    }, Qt::QueuedConnection);
}

QString failure(const std::exception_ptr &e) {
    try {
        std::rethrow_exception(e);
    } catch (const ConnectionError &) {
        return QStringLiteral("관리자가 꺼져 있습니다. 관리 창에서 「다시 켜기」를 눌러 주세요.");
    } catch (const std::exception &x) {
        QString m = QString::fromUtf8(x.what());
        return m.isEmpty() ? QStringLiteral("오류") : m;
    } catch (...) {
        return QStringLiteral("알 수 없는 오류");
    }
}
}

QString escapeHtml(const QString &text) {
    return text.toHtmlEscaped().replace(QLatin1Char('\''), QStringLiteral("&#x27;"));
}

QString rstrip(QString text, QChar c) {
    while (text.endsWith(c))
        text.chop(1);
    return text;
}

QLabel *label(const QString &text, const QString &name, bool wrap) {
    auto *w = new QLabel(text);
    w->setObjectName(name);
    w->setWordWrap(wrap);
    return w;
}

QPushButton *button(const QString &text, std::function<void()> slot, const QString &kind) {
    auto *w = new QPushButton(text);
    w->setAutoDefault(false);
    w->setCursor(Qt::PointingHandCursor);
    if (!kind.isEmpty())
        w->setProperty(kind.toUtf8().constData(), true);
    QObject::connect(w, &QPushButton::clicked, w, [slot] { slot(); });
    return w;
}

QHBoxLayout *row(const QList<QWidget *> &widgets, int stretch) {
    auto *box = new QHBoxLayout;
    box->setSpacing(8);
    for (int i = 0; i < widgets.size(); ++i) {
        if (i == stretch)
            box->addStretch();
        box->addWidget(widgets[i]);
    }
    return box;
}

QLabel *colored(const QString &text, const QString &color) {
    QLabel *w = label(text, QString(), true);
    w->setTextFormat(Qt::PlainText);
    w->setTextInteractionFlags(Qt::TextSelectableByMouse);
    w->setStyleSheet(QStringLiteral("color: %1;").arg(color));
    return w;
}

namespace {
class Elided : public QLabel {
public:
    using QLabel::QLabel;
    QSize minimumSizeHint() const override { return {fontMetrics().horizontalAdvance(QStringLiteral("가나다…")), QLabel::minimumSizeHint().height()}; }

protected:
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        style()->drawItemText(&p, contentsRect(), int(alignment()), palette(), isEnabled(),
                              fontMetrics().elidedText(text(), Qt::ElideRight, contentsRect().width()), foregroundRole());
    }
};

class VerticalScroll : public QScrollArea {
protected:
    bool eventFilter(QObject *o, QEvent *e) override {
        if (o == widget() && (e->type() == QEvent::LayoutRequest || e->type() == QEvent::Show))
            setMinimumWidth(widget()->minimumSizeHint().width() + verticalScrollBar()->sizeHint().width());
        return QScrollArea::eventFilter(o, e);
    }
};
}

QLabel *elided(const QString &text, const QString &name) {
    auto *w = new Elided(text);
    w->setObjectName(name);
    w->setTextFormat(Qt::PlainText);
    w->setToolTip(escapeHtml(text));
    return w;
}

QScrollArea *scrolled(QLayout *layout) {
    auto *inner = new QWidget;
    inner->setLayout(layout);
    auto *area = new VerticalScroll;
    area->setWidget(inner);
    area->setWidgetResizable(true);
    area->setFrameShape(QFrame::NoFrame);
    area->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    return area;
}

const char *const NOT_INPUT = "notInput";

QStringList typed(const QWidget *root) {
    QStringList out;
    for (const QWidget *w : root->findChildren<QWidget *>()) {
        if (w->property(NOT_INPUT).toBool())
            continue;
        if (auto *e = qobject_cast<const QLineEdit *>(w))
            out << e->text();
        else if (auto *c = qobject_cast<const QCheckBox *>(w))
            out << (c->isChecked() ? "1" : "0");
        else if (auto *b = qobject_cast<const QComboBox *>(w))
            out << b->currentText();
        else if (auto *t = qobject_cast<const QPlainTextEdit *>(w))
            out << t->toPlainText();
    }
    return out;
}

bool askDiscard(QWidget *parent) {
    return QMessageBox::question(parent, QStringLiteral("저장하지 않고 닫기"), QStringLiteral("적은 내용을 저장하지 않았습니다.\n버리고 닫을까요?")) == QMessageBox::Yes;
}

void Form::reject() {
    if (!before || typed(this) == *before || askDiscard(this))
        QDialog::reject();
}

QString str(const QJsonValue &v) {
    if (v.isString())
        return v.toString();
    if (v.isDouble()) {
        double d = v.toDouble();
        if (d == static_cast<double>(static_cast<qint64>(d)))
            return QString::number(static_cast<qint64>(d));
        return QString::number(d);
    }
    if (v.isBool())
        return v.toBool() ? QStringLiteral("True") : QStringLiteral("False");
    return QString();
}

bool truthy(const QJsonValue &v) {
    switch (v.type()) {
    case QJsonValue::Bool: return v.toBool();
    case QJsonValue::Double: return v.toDouble() != 0;
    case QJsonValue::String: return !v.toString().isEmpty();
    case QJsonValue::Array: return !v.toArray().isEmpty();
    case QJsonValue::Object: return !v.toObject().isEmpty();
    default: return false;
    }
}

QLineEdit *Form::text(const QJsonValue &value, const QString &hint) {
    auto *w = new QLineEdit(str(value));
    w->setPlaceholderText(hint);
    return w;
}

QLineEdit *Form::number(const QJsonValue &value, const QString &hint) {
    QLineEdit *w = text(value, hint);
    w->setValidator(new QIntValidator(1, 999999, w));
    return w;
}

Field *Form::field(const QString &title, QWidget *w, const QString &hint) {
    auto *box = new Field;
    auto *lay = new QVBoxLayout(box);
    lay->setContentsMargins(0, 0, 0, 0);
    lay->setSpacing(4);
    lay->addWidget(label(title, QStringLiteral("section")));
    lay->addWidget(w);
    if (!hint.isEmpty()) {
        box->note = label(hint, QStringLiteral("muted"), true);
        lay->addWidget(box->note);
    }
    w->setAccessibleName(title);
    return box;
}

QWidget *Form::pair(const QList<QWidget *> &fields) {
    auto *box = new QWidget;
    auto *lay = new QHBoxLayout(box);
    lay->setContentsMargins(0, 0, 0, 0);
    lay->setSpacing(14);
    for (QWidget *f : fields)
        lay->addWidget(f, 1, Qt::AlignTop);
    form->addWidget(box);
    return box;
}

QWidget *Form::picker(QLineEdit *w, bool folder) {
    auto pick = [this, w, folder] {
        QString path = folder ? QFileDialog::getExistingDirectory(this, QStringLiteral("폴더 선택"), w->text())
                              : QFileDialog::getOpenFileName(this, QStringLiteral("파일 선택"), w->text());
        if (!path.isEmpty())  // 폴더를 고르면 끝에 / 가 붙어 오기도 함
            w->setText(QDir::toNativeSeparators(QDir::cleanPath(path)));
    };
    auto *box = new QWidget;
    QHBoxLayout *lay = row({w, button(QStringLiteral("선택"), pick)});
    lay->setContentsMargins(0, 0, 0, 0);
    box->setLayout(lay);
    return box;
}

void Form::toggled(QCheckBox *check, const QList<QWidget *> &widgets) {
    for (QWidget *w : widgets) {
        w->setVisible(check->isChecked());
        connect(check, &QCheckBox::toggled, w, &QWidget::setVisible);
    }
}
