import 'package:flutter/material.dart';
import 'dart:async';
import 'package:audioplayers/audioplayers.dart';
import 'package:qr_flutter/qr_flutter.dart';

void main() {
  runApp(MyApp());
}

class MyApp extends StatelessWidget {
  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      home: POSScreen(),
    );
  }
}

class POSScreen extends StatefulWidget {
  @override
  _POSScreenState createState() => _POSScreenState();
}

class _POSScreenState extends State<POSScreen> {
  String _qrCodeData = 'equinox:E...?amount=X&memo=Y&chain=9333';
  AudioPlayer _audioPlayer = AudioPlayer();
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _startPolling();
  }

  @override
  void dispose() {
    _timer?.cancel();
    _audioPlayer.dispose();
    super.dispose();
  }

  void _startPolling() {
    _timer = Timer.periodic(Duration(seconds: 2), (timer) {
      // Simulate payment detection
      if (/* payment detected */) {
        _showPaymentConfirmation();
      }
    });
  }

  void _showPaymentConfirmation() async {
    await _audioPlayer.play(AssetSource('payment_alert.mp3'));
    showDialog(
      context: context,
      builder: (context) {
        return AlertDialog(
          title: Text('Payment Received'),
          content: Text('Payment confirmed!'),
          actions: <Widget>[
            TextButton(
              child: Text('OK'),
              onPressed: () {
                Navigator.of(context).pop();
              },
            ),
          ],
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: Text('Equinox POS'),
      ),
      body: Center(
        child: Column(
          mainAxisAlignment: MainAxisAlignment.center,
          children: <Widget>[
            QrImage(
              data: _qrCodeData,
              version: QrVersions.auto,
              size: 200.0,
            ),
            SizedBox(height: 20),
            ElevatedButton(
              onPressed: () {
                // Implement PDF receipt generation
              },
              child: Text('Download Receipt'),
            ),
          ],
        ),
      ),
    );
  }
}