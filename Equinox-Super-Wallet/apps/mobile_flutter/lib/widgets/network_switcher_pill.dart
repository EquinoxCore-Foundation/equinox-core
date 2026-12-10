import 'package:flutter/material.dart';
import '../services/network_controller.dart';

class NetworkColors {
  NetworkColors._();

  static const Color mainnetSolarGold = Color(0xFFF5B731);
  static const Color testnetCyberCyan = Color(0xFF00E5FF);

  static Color forNetwork(EquinoxNetwork network) =>
      network == EquinoxNetwork.mainnet ? mainnetSolarGold : testnetCyberCyan;
}

class NetworkSwitcherPill extends StatelessWidget {
  const NetworkSwitcherPill({
    super.key,
    this.compact = false,
    this.onNetworkChanged,
  });

  final bool compact;
  final ValueChanged<EquinoxNetwork>? onNetworkChanged;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: NetworkController.instance,
      builder: (context, _) {
        final controller = NetworkController.instance;
        final config = controller.config;
        final accent = NetworkColors.forNetwork(config.network);

        return PopupMenuButton<EquinoxNetwork>(
          key: const ValueKey('network-switcher-pill'),
          tooltip: 'Switch Equinox Network',
          color: const Color(0xFF131A2A),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(14),
            side: BorderSide(color: accent.withValues(alpha: 0.4)),
          ),
          onSelected: (selected) async {
            await controller.switchNetwork(selected);
            onNetworkChanged?.call(selected);
          },
          itemBuilder: (context) => [
            _buildMenuItem(
              network: EquinoxNetwork.mainnet,
              title: EquinoxNetworkConfig.mainnet.name,
              subtitle:
                  'Chain ${EquinoxNetworkConfig.mainnet.chainId} • ${EquinoxNetworkConfig.mainnet.addressPrefix}... • Real EQX',
              isSelected: config.isMainnet,
            ),
            _buildMenuItem(
              network: EquinoxNetwork.testnet,
              title: EquinoxNetworkConfig.testnet.name,
              subtitle:
                  'Chain ${EquinoxNetworkConfig.testnet.chainId} • ${EquinoxNetworkConfig.testnet.addressPrefix}... • Faucet On',
              isSelected: config.isTestnet,
            ),
          ],
          child: Container(
            padding: EdgeInsets.symmetric(
              horizontal: compact ? 10 : 12,
              vertical: compact ? 6 : 7,
            ),
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                colors: [
                  accent.withValues(alpha: 0.16),
                  accent.withValues(alpha: 0.08),
                ],
              ),
              borderRadius: BorderRadius.circular(20),
              border: Border.all(color: accent.withValues(alpha: 0.42)),
              boxShadow: [
                BoxShadow(
                  color: accent.withValues(alpha: 0.14),
                  blurRadius: 10,
                ),
              ],
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: 8,
                  height: 8,
                  decoration: BoxDecoration(
                    color: accent,
                    shape: BoxShape.circle,
                    boxShadow: [
                      BoxShadow(
                        color: accent.withValues(alpha: 0.65),
                        blurRadius: 6,
                      ),
                    ],
                  ),
                ),
                const SizedBox(width: 6),
                Text(
                  config.isMainnet ? 'Mainnet' : 'Testnet',
                  style: TextStyle(
                    color: accent,
                    fontSize: compact ? 11 : 12,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(width: 2),
                Icon(
                  Icons.keyboard_arrow_down_rounded,
                  color: accent,
                  size: compact ? 15 : 16,
                ),
              ],
            ),
          ),
        );
      },
    );
  }

  PopupMenuItem<EquinoxNetwork> _buildMenuItem({
    required EquinoxNetwork network,
    required String title,
    required String subtitle,
    required bool isSelected,
  }) {
    final accent = NetworkColors.forNetwork(network);
    return PopupMenuItem<EquinoxNetwork>(
      value: network,
      child: Row(
        children: [
          Container(
            width: 10,
            height: 10,
            decoration: BoxDecoration(
              color: accent,
              shape: BoxShape.circle,
            ),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  title,
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 13,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                Text(
                  subtitle,
                  style: const TextStyle(
                    color: Colors.white60,
                    fontSize: 10,
                  ),
                ),
              ],
            ),
          ),
          if (isSelected)
            Icon(Icons.check_circle_rounded, color: accent, size: 18),
        ],
      ),
    );
  }
}

class TestnetModeBanner extends StatelessWidget {
  const TestnetModeBanner({super.key});

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: NetworkController.instance,
      builder: (context, _) {
        final config = NetworkController.instance.config;
        if (!config.isTestnet) return const SizedBox.shrink();
        return Container(
          key: const ValueKey('testnet-mode-banner'),
          width: double.infinity,
          height: 34,
          padding: const EdgeInsets.symmetric(horizontal: 12),
          decoration: BoxDecoration(
            gradient: LinearGradient(
              begin: Alignment.centerLeft,
              end: Alignment.centerRight,
              colors: [
                NetworkColors.testnetCyberCyan.withValues(alpha: 0.05),
                NetworkColors.testnetCyberCyan.withValues(alpha: 0.11),
                NetworkColors.testnetCyberCyan.withValues(alpha: 0.05),
              ],
            ),
            border: Border.all(
              color: NetworkColors.testnetCyberCyan.withValues(alpha: 0.26),
            ),
            borderRadius: BorderRadius.circular(10),
          ),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              Container(
                width: 6,
                height: 6,
                decoration: BoxDecoration(
                  color: NetworkColors.testnetCyberCyan,
                  shape: BoxShape.circle,
                  boxShadow: [
                    BoxShadow(
                      color: NetworkColors.testnetCyberCyan
                          .withValues(alpha: 0.7),
                      blurRadius: 6,
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 7),
              const Icon(
                Icons.science_outlined,
                color: NetworkColors.testnetCyberCyan,
                size: 13.5,
              ),
              const SizedBox(width: 6),
              const Flexible(
                child: Text(
                  'TESTNET MODE — No Real Value',
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: NetworkColors.testnetCyberCyan,
                    fontSize: 11,
                    fontWeight: FontWeight.w700,
                    letterSpacing: 0.35,
                  ),
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}
